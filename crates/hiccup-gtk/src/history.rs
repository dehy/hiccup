// SPDX-License-Identifier: AGPL-3.0-or-later

//! The History pane: the project's exchanges, newest first, a page at a time
//! as the list scrolls, and new ones live; a filter bar, a context menu and
//! Export.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gio, glib};
use hiccup_control::api::{
    HistoryItem, HistoryListParams, HistorySummary, MessageKind, RepeaterNewParams, ScopeRuleParams,
};
use hiccup_ffi::{Hiccup, HiccupError};

use crate::message::MessageView;

const PAGE_SIZE: u32 = 500;

/// The pane and what drives it.
pub struct History {
    hiccup: Arc<Hiccup>,
    /// The rows: each a `BoxedAnyObject` holding a `HistorySummary`.
    store: gio::ListStore,
    filter: Filter,
    toasts: adw::ToastOverlay,
    /// The list's vertical scroll, to stay at the top as rows arrive.
    scroll: gtk::Adjustment,
    loading_older: Cell<bool>,
    /// No older exchange matches the filter.
    complete: Cell<bool>,
    refreshing: Cell<bool>,
    refresh_again: Cell<bool>,
    /// The exchange the actions act on: the selected row.
    menu_target: Rc<Cell<u64>>,
}

/// The filter bar's fields: empty ones match everything.
struct Filter {
    host: gtk::Entry,
    method: gtk::Entry,
    status: gtk::Entry,
    mime: gtk::Entry,
    search: gtk::Entry,
    in_scope: gtk::CheckButton,
}

impl History {
    /// The pane, showing `hiccup`'s history.
    pub fn new(hiccup: Arc<Hiccup>) -> (Rc<Self>, gtk::Widget) {
        let entry = |placeholder: &str, chars: i32| {
            gtk::Entry::builder()
                .placeholder_text(placeholder)
                .width_chars(chars)
                .build()
        };
        let filter = Filter {
            host: entry("Host", 14),
            method: entry("Method", 7),
            status: entry("Status", 6),
            mime: entry("MIME", 10),
            search: entry("Search", 14),
            in_scope: gtk::CheckButton::with_label("In scope"),
        };
        filter.search.set_tooltip_text(Some(
            "Text found in the request or the response, case-sensitive",
        ));
        let history = Rc::new(Self {
            hiccup,
            store: gio::ListStore::new::<glib::BoxedAnyObject>(),
            filter,
            toasts: adw::ToastOverlay::new(),
            scroll: gtk::Adjustment::default(),
            loading_older: Cell::new(false),
            complete: Cell::new(false),
            refreshing: Cell::new(false),
            refresh_again: Cell::new(false),
            menu_target: Rc::default(),
        });

        let clear = gtk::Button::with_label("Clear");
        let export = gtk::Button::with_label("Export…");
        export.set_tooltip_text(Some(
            "Export what the filter shows, as hiccup history export does",
        ));
        let bar = gtk::Box::builder()
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        let f = &history.filter;
        f.search.set_hexpand(true);
        for widget in [
            f.host.upcast_ref::<gtk::Widget>(),
            f.method.upcast_ref(),
            f.status.upcast_ref(),
            f.mime.upcast_ref(),
            f.search.upcast_ref(),
            f.in_scope.upcast_ref(),
            clear.upcast_ref(),
            export.upcast_ref(),
        ] {
            bar.append(widget);
        }
        // The fields keep their width; below it, the bar scrolls sideways.
        let bar_scroller = gtk::ScrolledWindow::builder()
            .child(&bar)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .build();

        // No row selected by default: GTK keeps a selected row in view, which
        // would push the rows added on top out of sight.
        let selection = gtk::SingleSelection::new(Some(history.store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let table = gtk::ColumnView::new(Some(selection.clone()));
        table.add_css_class("data-table");

        // The actions on the selected exchange, also opened by right-clicking
        // a row (which selects it).
        let menu = gio::Menu::new();
        for items in [
            &[("Send to Repeater", "history.repeater")][..],
            &[
                ("Copy Raw Request", "history.raw"),
                ("Copy as curl", "history.curl"),
            ],
            &[("Add Host to Scope", "history.scope")],
        ] {
            let section = gio::Menu::new();
            for (label, action) in items {
                section.append(Some(label), Some(action));
            }
            menu.append_section(None, &section);
        }
        let actions = gtk::MenuButton::builder()
            .menu_model(&menu)
            .icon_name("view-more-symbolic")
            .tooltip_text("Actions on the selected exchange")
            .sensitive(false)
            .build();
        bar.append(&actions);
        let target = history.menu_target.clone();
        let button = actions.clone();
        selection.connect_selected_item_notify(move |selection| {
            let id = selection
                .selected_item()
                .and_downcast::<glib::BoxedAnyObject>()
                .map(|row| row.borrow::<HistorySummary>().id);
            button.set_sensitive(id.is_some());
            if let Some(id) = id {
                target.set(id);
            }
        });
        for (title, expand, cell) in COLUMNS {
            table.append_column(&column(&selection, &actions, title, *expand, *cell));
        }
        // GTK scrolls the table both ways, its header included.
        let scroller = gtk::ScrolledWindow::builder()
            .child(&table)
            .vadjustment(&history.scroll)
            .vexpand(true)
            .build();
        let older = Rc::downgrade(&history);
        scroller.vadjustment().connect_value_changed(move |a| {
            // The end of the list is near: load the next page.
            if a.value() + a.page_size() * 2.0 >= a.upper()
                && let Some(history) = older.upgrade()
            {
                glib::spawn_future_local(async move { history.load_older().await });
            }
        });

        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.append(&bar_scroller);
        list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        list.append(&scroller);
        let content = gtk::Paned::builder()
            .orientation(gtk::Orientation::Vertical)
            .start_child(&list)
            .end_child(&history.exchange_view(&selection))
            .resize_start_child(true)
            .resize_end_child(true)
            .position(300)
            .build();
        history.toasts.set_child(Some(&content));
        history.toasts.set_vexpand(true);

        let apply = {
            let history = Rc::downgrade(&history);
            move || {
                if let Some(history) = history.upgrade() {
                    glib::spawn_future_local(async move { history.reload().await });
                }
            }
        };
        for entry in [&f.host, &f.method, &f.status, &f.mime, &f.search] {
            let apply = apply.clone();
            entry.connect_activate(move |_| apply());
        }
        let on_toggle = apply.clone();
        f.in_scope.connect_toggled(move |_| on_toggle());
        let cleared = Rc::downgrade(&history);
        clear.connect_clicked(move |_| {
            if let Some(history) = cleared.upgrade() {
                let f = &history.filter;
                for entry in [&f.host, &f.method, &f.status, &f.mime, &f.search] {
                    entry.set_text("");
                }
                // Unticking reloads on its own.
                if f.in_scope.is_active() {
                    f.in_scope.set_active(false);
                } else {
                    apply();
                }
            }
        });
        let exporting = Rc::downgrade(&history);
        export.connect_clicked(move |button| {
            if let Some(history) = exporting.upgrade() {
                let owner = button.root().and_downcast::<gtk::Window>();
                glib::spawn_future_local(async move { history.export(owner).await });
            }
        });
        history.add_actions();
        let widget = history.toasts.clone().upcast();
        let first = history.clone();
        glib::spawn_future_local(async move { first.reload().await });
        (history, widget)
    }

    /// The exchange selected in `selection`, below the list: its request
    /// and response, side by side.
    fn exchange_view(self: &Rc<Self>, selection: &gtk::SingleSelection) -> gtk::Stack {
        let request = MessageView::new("Request");
        let response = MessageView::new("Response");
        let exchange = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(request.widget())
            .end_child(response.widget())
            .resize_start_child(true)
            .resize_end_child(true)
            .build();
        let none = adw::StatusPage::builder()
            .description("Select an exchange to see its request and response.")
            .build();
        let below = gtk::Stack::new();
        below.add_named(&none, Some("none"));
        below.add_named(&exchange, Some("exchange"));
        let shown = Rc::downgrade(self);
        let view = below.clone();
        selection.connect_selected_item_notify(move |selection| {
            let id = selection
                .selected_item()
                .and_downcast::<glib::BoxedAnyObject>()
                .map(|row| row.borrow::<HistorySummary>().id);
            let (Some(history), Some(id)) = (shown.upgrade(), id) else {
                view.set_visible_child_name("none");
                return;
            };
            let (view, request, response) = (view.clone(), request.clone(), response.clone());
            glib::spawn_future_local(async move {
                match history.hiccup.history_show(id).await {
                    Ok(item) => {
                        show_exchange(&request, &response, item);
                        view.set_visible_child_name("exchange");
                    }
                    Err(e) => history.notify(&e.to_string()),
                }
            });
        });
        below
    }

    /// Lists again from the newest, e.g. after the filter changed.
    async fn reload(self: Rc<Self>) {
        self.store.remove_all();
        self.complete.set(false);
        self.load_older().await;
    }

    /// The next page, once the list is scrolled near its end.
    async fn load_older(self: Rc<Self>) {
        if self.loading_older.get() || self.complete.get() {
            return;
        }
        self.loading_older.set(true);
        let before = self.last_id();
        match self.hiccup.history_list(self.params(before, None)).await {
            Ok(page) => {
                self.complete.set(page.items.len() < PAGE_SIZE as usize);
                let rows: Vec<_> = page
                    .items
                    .into_iter()
                    .map(glib::BoxedAnyObject::new)
                    .collect();
                self.store.extend_from_slice(&rows);
            }
            Err(e) => self.notify(&e.to_string()),
        }
        self.loading_older.set(false);
    }

    /// Adds what was recorded since the newest shown (`history.recorded`).
    /// Calls that arrive while one runs are folded into one more.
    pub async fn refresh(self: Rc<Self>) {
        if self.refreshing.replace(true) {
            self.refresh_again.set(true);
            return;
        }
        loop {
            self.refresh_again.set(false);
            if let Some(newest) = self.summary(0).map(|s| s.id) {
                if let Err(e) = self.add_newer(newest).await {
                    self.notify(&e.to_string());
                }
            } else {
                // Empty so far: the first load found nothing, so it is no
                // longer complete.
                self.complete.set(false);
                self.clone().load_older().await;
            }
            if !self.refresh_again.get() {
                break;
            }
        }
        self.refreshing.set(false);
    }

    async fn add_newer(&self, newest: u64) -> Result<(), HiccupError> {
        let mut newer = Vec::new();
        let mut before = None;
        // Newest first: page down to the newest shown.
        loop {
            let page = self
                .hiccup
                .history_list(self.params(before, Some(newest)))
                .await?;
            let full = page.items.len() == PAGE_SIZE as usize;
            before = page.items.last().map(|s| s.id);
            newer.extend(page.items.into_iter().map(glib::BoxedAnyObject::new));
            if !full {
                break;
            }
        }
        // At the top, stay there: the new rows show.
        let at_top = self.scroll.value() <= 0.0;
        self.store.splice(0, 0, &newer);
        if at_top {
            let scroll = self.scroll.clone();
            glib::idle_add_local_once(move || scroll.set_value(0.0));
        }
        Ok(())
    }

    /// The context menu's actions, on the exchange ID they are given.
    fn add_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        for name in ["repeater", "raw", "curl", "scope"] {
            let action = gio::SimpleAction::new(name, None);
            let history = Rc::downgrade(self);
            action.connect_activate(move |action, _| {
                let Some(history) = history.upgrade() else {
                    return;
                };
                let id = history.menu_target.get();
                let name = action.name();
                glib::spawn_future_local(async move { history.act(&name, id).await });
            });
            group.add_action(&action);
        }
        self.toasts.insert_action_group("history", Some(&group));
    }

    async fn act(self: Rc<Self>, action: &str, id: u64) {
        let done = match action {
            "repeater" => self
                .hiccup
                .repeater_new(RepeaterNewParams {
                    from_history: Some(id),
                    ..RepeaterNewParams::default()
                })
                .await
                .map(|tab| format!("Sent to Repeater as tab {}, {}.", tab.id, tab.name)),
            "raw" => self.hiccup.history_show(id).await.map(|item| {
                self.copy(&String::from_utf8_lossy(&item.received));
                format!("Copied request {id} as text, as the proxy received it.")
            }),
            "curl" => match self.hiccup.history_show(id).await {
                Ok(item) => {
                    let s = item.summary;
                    hiccup_ffi::curl_command(item.forwarded, s.tls, s.upstream).map(|curl| {
                        self.copy(&curl);
                        "Copied the request as a curl command.".to_owned()
                    })
                }
                Err(e) => Err(e),
            },
            _ => {
                let added = self.add_host_to_scope(id).await;
                if added.is_ok() && self.filter.in_scope.is_active() {
                    self.clone().reload().await;
                }
                added
            }
        };
        self.notify(&done.unwrap_or_else(|e| e.to_string()));
    }

    async fn add_host_to_scope(&self, id: u64) -> Result<String, HiccupError> {
        let Some(host) = (0..self.store.n_items())
            .filter_map(|i| self.summary(i))
            .find(|s| s.id == id)
            .map(|s| host(&s.upstream).to_owned())
        else {
            return Ok(String::new());
        };
        let rule = ScopeRuleParams {
            host: Some(host.clone()),
            ..ScopeRuleParams::default()
        };
        if self.hiccup.scope_list().await?.rules.contains(&rule) {
            return Ok(format!("{host} is already in the scope."));
        }
        self.hiccup.scope_add(rule).await?;
        Ok(format!(
            "Added {host} to the scope: \u{201c}In scope\u{201d} now shows its exchanges."
        ))
    }

    /// Writes what the filter matches, as `hiccup history export` does.
    async fn export(&self, owner: Option<gtk::Window>) {
        let dialog = gtk::FileDialog::builder()
            .initial_name("history.jsonl")
            .build();
        let Some(path) = dialog
            .save_future(owner.as_ref())
            .await
            .ok()
            .and_then(|f| f.path())
        else {
            return;
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let done = self
            .hiccup
            .history_export(self.params(None, None), path.display().to_string())
            .await
            .map(|n| format!("Exported {n} exchanges to {}.", name.unwrap_or_default()));
        self.notify(&done.unwrap_or_else(|e| e.to_string()));
    }

    fn params(&self, before: Option<u64>, after: Option<u64>) -> HistoryListParams {
        let f = &self.filter;
        let text = |e: &gtk::Entry| Some(e.text().trim().to_owned()).filter(|t| !t.is_empty());
        HistoryListParams {
            host: text(&f.host),
            method: text(&f.method).map(|m| m.to_uppercase()),
            status: text(&f.status).and_then(|s| s.parse().ok()),
            mime: text(&f.mime),
            search: text(&f.search),
            in_scope: f.in_scope.is_active(),
            before,
            after,
            limit: Some(PAGE_SIZE),
        }
    }

    fn summary(&self, position: u32) -> Option<HistorySummary> {
        let row = self
            .store
            .item(position)?
            .downcast::<glib::BoxedAnyObject>()
            .ok()?;
        Some(row.borrow::<HistorySummary>().clone())
    }

    fn last_id(&self) -> Option<u64> {
        self.store
            .n_items()
            .checked_sub(1)
            .and_then(|i| self.summary(i))
            .map(|s| s.id)
    }

    fn copy(&self, text: &str) {
        self.toasts.clipboard().set_text(text);
    }

    fn notify(&self, text: &str) {
        if !text.is_empty() {
            self.toasts.add_toast(adw::Toast::new(text));
        }
    }
}

/// A column whose cells show `cell` of each row. Right-clicking one selects
/// its row and opens `actions`.
fn column(
    selection: &gtk::SingleSelection,
    actions: &gtk::MenuButton,
    title: &str,
    expand: bool,
    cell: CellText,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let (selection, actions) = (selection.downgrade(), actions.downgrade());
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let label = gtk::Label::builder().xalign(0.0).build();
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let right_click = gtk::GestureClick::builder().button(3).build();
        let (shown, selection, actions) = (item.clone(), selection.clone(), actions.clone());
        right_click.connect_released(move |_, _, _, _| {
            if let (Some(selection), Some(actions)) = (selection.upgrade(), actions.upgrade()) {
                selection.set_selected(shown.position());
                actions.popup();
            }
        });
        label.add_controller(right_click);
        item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let (Some(row), Some(label)) = (
            item.item().and_downcast::<glib::BoxedAnyObject>(),
            item.child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };
        label.set_text(&cell(&row.borrow::<HistorySummary>()));
    });
    gtk::ColumnViewColumn::builder()
        .title(title)
        .factory(&factory)
        .expand(expand)
        .resizable(true)
        .build()
}

/// A cell's text, from its row.
type CellText = fn(&HistorySummary) -> String;

/// Shows an exchange's messages: the request as sent to the server, the
/// response as the server sent it. Titles say when the intercept queue
/// edited one.
fn show_exchange(request: &MessageView, response: &MessageView, item: HistoryItem) {
    let s = &item.summary;
    request.set_title(if s.request_edited {
        "Request, as sent (edited in the intercept queue)"
    } else {
        "Request"
    });
    response.set_title(if s.response_edited {
        "Response, as received (edited before it was delivered)"
    } else {
        "Response"
    });
    // As sent to the server: origin-form, with any edits.
    request.show(Some(item.forwarded), MessageKind::Request, false);
    response.show(item.response, MessageKind::Response, false);
}

/// The columns: title, whether it takes the spare width, and its text.
const COLUMNS: &[(&str, bool, CellText)] = &[
    ("#", false, |s| s.id.to_string()),
    ("Method", false, |s| s.method.clone()),
    ("Host", false, |s| host(&s.upstream).to_owned()),
    ("Target", true, |s| path(&s.target).to_owned()),
    ("Status", false, |s| {
        s.status.map_or_else(
            || {
                if s.error.is_some() {
                    "failed".into()
                } else {
                    String::new()
                }
            },
            |c| c.to_string(),
        )
    }),
    ("MIME", false, |s| s.mime.clone().unwrap_or_default()),
    ("Size", false, |s| {
        s.response_size
            .map(|n| format!("{n} B"))
            .unwrap_or_default()
    }),
    ("Time", false, |s| format!("{} ms", s.duration_ms)),
];

/// A request target without its scheme and host, as the server got it (the
/// Host column has the host): `http://host/a?b` (absolute-form, plain HTTP
/// through a proxy) is `/a?b`.
pub(crate) fn path(target: &str) -> &str {
    let Some((_, rest)) = target.split_once("://") else {
        return target;
    };
    rest.find('/').map_or("/", |slash| &rest[slash..])
}

/// The upstream host, without its port.
pub(crate) fn host(upstream: &str) -> &str {
    upstream.rsplit_once(':').map_or(upstream, |(host, _)| host)
}

#[cfg(test)]
mod tests {
    use super::host;

    #[test]
    fn a_target_shows_as_the_server_got_it() {
        assert_eq!(super::path("http://h:8080/a?b=1"), "/a?b=1");
        assert_eq!(super::path("https://h"), "/");
        assert_eq!(super::path("/a"), "/a");
        assert_eq!(super::path("*"), "*");
    }

    #[test]
    fn the_host_drops_the_port() {
        assert_eq!(host("api.example.com:443"), "api.example.com");
        assert_eq!(host("[::1]:8080"), "[::1]");
        assert_eq!(host("bare"), "bare");
    }
}
