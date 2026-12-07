// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Intercept page: what to hold, the queue of held messages (live), and
//! the selected one in the editor, to forward as edited or drop.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gio, glib};
use hiccup_control::api::{
    ForwardParams, InterceptRulesParams, InterceptSettingsParams, MessageKind, PendingItem,
    PendingSummary,
};
use hiccup_ffi::{Hiccup, HiccupError};

use crate::history::{host, path};
use crate::message::MessageView;

/// A row: the held message, and when the queue was listed (its waiting time
/// counts on from there).
struct Row {
    summary: PendingSummary,
    listed: Instant,
}

/// The page and what drives it.
pub struct Intercept {
    hiccup: Arc<Hiccup>,
    /// The rows: each a `BoxedAnyObject` holding a `Row`.
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    rules: Rules,
    forward_all: gtk::Button,
    editor: Rc<MessageView>,
    fix: gtk::CheckButton,
    /// The editor and its buttons, or why nothing is shown.
    below: gtk::Stack,
    empty: adw::StatusPage,
    toasts: adw::ToastOverlay,
    /// The held message shown, and its bytes as edited.
    selected: RefCell<Option<PendingItem>>,
    edited: RefCell<Option<Vec<u8>>>,
    /// The item last asked for: a late answer for another one is ignored.
    wanted: Cell<Option<u64>>,
    /// The item in the editor: shown again only when it changes, so that a
    /// refresh keeps the cursor.
    in_editor: Cell<Option<u64>>,
    /// Set while the rules bar shows the core's settings, so that it is not
    /// taken as a change to apply.
    showing_rules: Cell<bool>,
    refreshing: Cell<bool>,
    refresh_again: Cell<bool>,
}

/// The rules bar: one set of rules for both directions, as the CLI's
/// `intercept on` gives them.
struct Rules {
    requests: gtk::CheckButton,
    responses: gtk::CheckButton,
    hosts: gtk::Entry,
    methods: gtk::Entry,
    path: gtk::Entry,
    in_scope: gtk::CheckButton,
    /// Seconds; empty: forever.
    timeout: gtk::Entry,
    /// 0: forward, 1: drop.
    on_timeout: gtk::DropDown,
}

impl Intercept {
    /// The page, for `hiccup`'s queue.
    pub fn new(hiccup: Arc<Hiccup>) -> (Rc<Self>, gtk::Widget) {
        let entry = |placeholder: &str, chars: i32, tip: &str| {
            gtk::Entry::builder()
                .placeholder_text(placeholder)
                .width_chars(chars)
                .tooltip_text(tip)
                .build()
        };
        let rules = Rules {
            requests: gtk::CheckButton::with_label("Requests"),
            responses: gtk::CheckButton::with_label("Responses"),
            hosts: entry(
                "Hosts",
                16,
                "Host patterns, comma-separated: example.com, *.example.com",
            ),
            methods: entry("Methods", 9, "Methods, comma-separated: POST, PUT"),
            path: entry(
                "Path",
                16,
                "A regular expression matched against the path and query",
            ),
            in_scope: gtk::CheckButton::with_label("In scope"),
            timeout: entry("Timeout", 7, "Seconds a message may wait; empty: forever"),
            on_timeout: gtk::DropDown::from_strings(&["then forward", "then drop"]),
        };
        rules.path.set_hexpand(true);
        let forward_all = gtk::Button::builder()
            .label("Forward All")
            .sensitive(false)
            .build();
        let selection = gtk::SingleSelection::new(None::<gio::ListStore>);
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        selection.set_model(Some(&store));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let editor = MessageView::new("");
        let page = Rc::new(Self {
            hiccup,
            store,
            selection,
            rules,
            forward_all,
            editor,
            fix: gtk::CheckButton::with_label("Update Content-Length"),
            below: gtk::Stack::new(),
            empty: adw::StatusPage::new(),
            toasts: adw::ToastOverlay::new(),
            selected: RefCell::default(),
            edited: RefCell::default(),
            wanted: Cell::default(),
            in_editor: Cell::default(),
            showing_rules: Cell::new(false),
            refreshing: Cell::new(false),
            refresh_again: Cell::new(false),
        });
        let content = gtk::Paned::builder()
            .orientation(gtk::Orientation::Vertical)
            .start_child(&page.queue())
            .end_child(&page.editor_view())
            .resize_start_child(true)
            .resize_end_child(true)
            .position(220)
            .build();
        page.toasts.set_child(Some(&content));
        page.toasts.set_vexpand(true);
        page.toasts.add_controller(page.shortcuts());
        page.connect();
        page.show_item();
        (page.clone(), page.toasts.clone().upcast())
    }

    /// The rules bar and the queue.
    fn queue(&self) -> gtk::Box {
        let r = &self.rules;
        let bar = gtk::Box::builder()
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        for widget in [
            r.requests.upcast_ref::<gtk::Widget>(),
            r.responses.upcast_ref(),
            r.hosts.upcast_ref(),
            r.methods.upcast_ref(),
            r.path.upcast_ref(),
            r.in_scope.upcast_ref(),
            r.timeout.upcast_ref(),
            r.on_timeout.upcast_ref(),
            self.forward_all.upcast_ref(),
        ] {
            bar.append(widget);
        }
        // The fields keep their width; below it, the bar scrolls sideways.
        let bar_scroller = gtk::ScrolledWindow::builder()
            .child(&bar)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let table = gtk::ColumnView::new(Some(self.selection.clone()));
        table.add_css_class("data-table");
        for (title, expand, cell) in COLUMNS {
            table.append_column(&column(title, *expand, *cell, false));
        }
        table.append_column(&column("Waiting", false, waiting, true));
        let scroller = gtk::ScrolledWindow::builder()
            .child(&table)
            .vexpand(true)
            .build();
        let queue = gtk::Box::new(gtk::Orientation::Vertical, 0);
        queue.append(&bar_scroller);
        queue.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        queue.append(&scroller);
        queue
    }

    /// The editor with its buttons, or why there is none.
    fn editor_view(&self) -> gtk::Stack {
        self.fix.set_tooltip_text(Some(
            "Keep Content-Length to the body's length as you edit; no other byte changes",
        ));
        let drop = gtk::Button::builder()
            .label("Drop")
            .tooltip_text("The client gets a 502 response from Hiccup (Ctrl+Alt+Backspace)")
            .action_name("intercept.drop")
            .build();
        drop.add_css_class("destructive-action");
        let forward = gtk::Button::builder()
            .label("Forward")
            .tooltip_text("Send it on, with your edits, byte for byte (Ctrl+Enter)")
            .action_name("intercept.forward")
            .build();
        forward.add_css_class("suggested-action");
        let buttons = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::End)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        buttons.append(&self.fix);
        buttons.append(&drop);
        buttons.append(&forward);
        let held = gtk::Box::new(gtk::Orientation::Vertical, 0);
        held.append(self.editor.widget());
        held.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        held.append(&buttons);
        self.below.add_named(&self.empty, Some("none"));
        self.below.add_named(&held, Some("held"));
        self.below.clone()
    }

    /// Ctrl+Enter forwards, Ctrl+Alt+Backspace drops (not Ctrl+Backspace: in
    /// the editor, it deletes a word). Taken before the editor, which would
    /// handle Enter and Backspace itself.
    fn shortcuts(&self) -> gtk::ShortcutController {
        let controller = gtk::ShortcutController::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (trigger, action) in [
            ("<Control>Return", "intercept.forward"),
            ("<Control><Alt>BackSpace", "intercept.drop"),
        ] {
            controller.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(trigger),
                Some(gtk::NamedAction::new(action)),
            ));
        }
        controller
    }

    /// The controls' signals and the actions.
    fn connect(self: &Rc<Self>) {
        let r = &self.rules;
        let apply = {
            let page = Rc::downgrade(self);
            move || {
                if let Some(page) = page.upgrade()
                    && !page.showing_rules.get()
                {
                    glib::spawn_future_local(async move { page.apply().await });
                }
            }
        };
        for entry in [&r.hosts, &r.methods, &r.path, &r.timeout] {
            let apply = apply.clone();
            entry.connect_activate(move |_| apply());
        }
        for check in [&r.requests, &r.responses, &r.in_scope] {
            let apply = apply.clone();
            check.connect_toggled(move |_| apply());
        }
        r.on_timeout.connect_selected_notify(move |_| apply());

        let page = Rc::downgrade(self);
        self.selection
            .connect_selected_item_notify(move |selection| {
                let id = selection
                    .selected_item()
                    .and_downcast::<glib::BoxedAnyObject>()
                    .map(|row| row.borrow::<Row>().summary.id);
                if let Some(page) = page.upgrade() {
                    glib::spawn_future_local(async move { page.select(id).await });
                }
            });
        let page = Rc::downgrade(self);
        self.editor.set_edited(move |bytes| {
            if let Some(page) = page.upgrade() {
                *page.edited.borrow_mut() = Some(bytes);
            }
        });
        let page = Rc::downgrade(self);
        self.editor.set_fix(move |bytes| match page.upgrade() {
            Some(page) => page.fixed(bytes),
            None => bytes,
        });
        let page = Rc::downgrade(self);
        self.fix.connect_toggled(move |_| {
            let Some(page) = page.upgrade() else { return };
            let fixed = page.edited.borrow().clone().map(|raw| page.fixed(raw));
            if let (Some(fixed), Some(kind)) = (fixed, page.kind()) {
                *page.edited.borrow_mut() = Some(fixed.clone());
                page.editor.show(Some(fixed), kind, true);
            }
        });

        let group = gio::SimpleActionGroup::new();
        for name in ["forward", "drop", "forward-all"] {
            let action = gio::SimpleAction::new(name, None);
            let page = Rc::downgrade(self);
            action.connect_activate(move |action, _| {
                if let Some(page) = page.upgrade() {
                    let name = action.name();
                    glib::spawn_future_local(async move { page.act(&name).await });
                }
            });
            group.add_action(&action);
        }
        self.toasts.insert_action_group("intercept", Some(&group));
        self.forward_all
            .set_action_name(Some("intercept.forward-all"));
    }

    /// Reads the settings and the queue: when the page is shown, since the
    /// CLI may have changed the rules (#106).
    pub async fn load(self: Rc<Self>) {
        match self.hiccup.intercept_status().await {
            Ok(status) => self.show_rules(&status.settings),
            Err(e) => self.notify(&e.to_string()),
        }
        self.refresh().await;
    }

    /// Lists the queue again (an item was held or resolved). Rows still
    /// held stay, so the selection holds. Calls that arrive while one runs
    /// are folded into one more.
    pub async fn refresh(self: Rc<Self>) {
        if self.refreshing.replace(true) {
            self.refresh_again.set(true);
            return;
        }
        loop {
            self.refresh_again.set(false);
            match self.hiccup.intercept_list().await {
                Ok(list) => self.update(list),
                Err(e) => self.notify(&e.to_string()),
            }
            if !self.refresh_again.get() {
                break;
            }
        }
        self.refreshing.set(false);
    }

    fn update(&self, list: Vec<PendingSummary>) {
        for i in (0..self.store.n_items()).rev() {
            if self
                .id_at(i)
                .is_some_and(|id| !list.iter().any(|s| s.id == id))
            {
                self.store.remove(i);
            }
        }
        let shown: Vec<u64> = (0..self.store.n_items())
            .filter_map(|i| self.id_at(i))
            .collect();
        let listed = Instant::now();
        let new: Vec<_> = list
            .into_iter()
            .filter(|s| !shown.contains(&s.id))
            .map(|summary| glib::BoxedAnyObject::new(Row { summary, listed }))
            .collect();
        self.store.extend_from_slice(&new);
        self.forward_all.set_sensitive(self.store.n_items() > 0);
        // Resolved elsewhere (the CLI, a timeout), or held before the page
        // opened: select the first one.
        if self.selection.selected_item().is_none() && self.store.n_items() > 0 {
            self.selection.set_selected(0);
        }
        self.show_item();
    }

    /// Sends the rules bar to the core. Turning a direction off forwards
    /// what it held.
    async fn apply(self: Rc<Self>) {
        let r = &self.rules;
        let timeout = match timeout_ms(&r.timeout.text()) {
            Ok(timeout) => timeout,
            Err(why) => return self.notify(why),
        };
        let list = |e: &gtk::Entry| -> Vec<String> {
            e.text()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let path = r.path.text().trim().to_owned();
        let on = InterceptRulesParams {
            hosts: list(&r.hosts),
            methods: list(&r.methods).iter().map(|m| m.to_uppercase()).collect(),
            path: Some(path).filter(|p| !p.is_empty()),
            in_scope: r.in_scope.is_active(),
        };
        let settings = InterceptSettingsParams {
            requests: r.requests.is_active().then(|| on.clone()),
            responses: r.responses.is_active().then_some(on),
            timeout_ms: timeout,
            on_timeout: Some(
                if r.on_timeout.selected() == 1 {
                    "drop"
                } else {
                    "forward"
                }
                .to_owned(),
            ),
        };
        match self.hiccup.intercept_set(settings).await {
            Ok(status) => self.show_rules(&status.settings),
            Err(e) => self.notify(&e.to_string()),
        }
        self.clone().refresh().await;
    }

    /// The rules bar from the core's settings. Both directions share one set
    /// of rules here; the requests' win when the CLI set them apart.
    fn show_rules(&self, settings: &InterceptSettingsParams) {
        let r = &self.rules;
        let on = settings.requests.as_ref().or(settings.responses.as_ref());
        self.showing_rules.set(true);
        r.requests.set_active(settings.requests.is_some());
        r.responses.set_active(settings.responses.is_some());
        r.hosts
            .set_text(&on.map(|o| o.hosts.join(", ")).unwrap_or_default());
        r.methods
            .set_text(&on.map(|o| o.methods.join(", ")).unwrap_or_default());
        r.path
            .set_text(on.and_then(|o| o.path.as_deref()).unwrap_or_default());
        r.in_scope.set_active(on.is_some_and(|o| o.in_scope));
        r.timeout.set_text(
            &settings
                .timeout_ms
                .map(|ms| (Duration::from_millis(ms).as_secs_f64()).to_string())
                .unwrap_or_default(),
        );
        r.on_timeout
            .set_selected(u32::from(settings.on_timeout.as_deref() == Some("drop")));
        self.showing_rules.set(false);
        self.show_item();
    }

    /// Shows the item `id`, or none. Nothing is actionable until it is.
    async fn select(self: Rc<Self>, id: Option<u64>) {
        if id.is_some() && self.selected.borrow().as_ref().map(|i| i.summary.id) == id {
            return;
        }
        self.wanted.set(id);
        *self.selected.borrow_mut() = None;
        *self.edited.borrow_mut() = None;
        self.show_item();
        let Some(id) = id else { return };
        let shown = self.hiccup.intercept_show(id).await;
        if self.wanted.get() != Some(id) {
            return;
        }
        match shown {
            Ok(item) => {
                *self.edited.borrow_mut() = Some(item.raw.clone());
                *self.selected.borrow_mut() = Some(item);
                self.show_item();
            }
            Err(e) => self.notify(&e.to_string()),
        }
    }

    /// The editor for the selected item, or why there is none.
    fn show_item(&self) {
        let selected = self.selected.borrow();
        let Some(item) = selected.as_ref() else {
            let on = self.rules.requests.is_active() || self.rules.responses.is_active();
            self.empty.set_description(Some(if on {
                "Nothing held. Matching messages wait here until you forward or drop them."
            } else {
                "Turn on Requests or Responses to hold matching messages here."
            }));
            self.below.set_visible_child_name("none");
            self.in_editor.set(None);
            return;
        };
        let s = &item.summary;
        if self.in_editor.replace(Some(s.id)) == Some(s.id) {
            return;
        }
        self.editor.set_title(&format!(
            "Held {} {}: edit, then forward or drop",
            s.direction, s.id
        ));
        self.editor
            .show(self.edited.borrow().clone(), kind(s), true);
        self.below.set_visible_child_name("held");
    }

    /// `raw` with its Content-Length right, if asked.
    fn fixed(&self, raw: Vec<u8>) -> Vec<u8> {
        match self.kind() {
            Some(kind) if self.fix.is_active() => hiccup_ffi::update_content_length(raw, kind),
            _ => raw,
        }
    }

    fn kind(&self) -> Option<MessageKind> {
        self.selected.borrow().as_ref().map(|i| kind(&i.summary))
    }

    async fn act(self: Rc<Self>, action: &str) {
        let item = self.selected.borrow().clone();
        let done: Result<(), HiccupError> = match (action, item) {
            ("forward-all", _) => self.hiccup.intercept_forward_all().await.map(|_| ()),
            ("forward", Some(item)) => {
                // As edited, if it was.
                let raw = self.edited.borrow().clone().filter(|e| *e != item.raw);
                let id = item.summary.id;
                self.hiccup
                    .intercept_forward(ForwardParams { id, raw })
                    .await
            }
            ("drop", Some(item)) => self.hiccup.intercept_drop(item.summary.id).await,
            _ => return,
        };
        if let Err(e) = done {
            self.notify(&e.to_string());
        }
        self.refresh().await;
    }

    fn id_at(&self, position: u32) -> Option<u64> {
        let row = self
            .store
            .item(position)?
            .downcast::<glib::BoxedAnyObject>()
            .ok()?;
        Some(row.borrow::<Row>().summary.id)
    }

    fn notify(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }
}

fn kind(s: &PendingSummary) -> MessageKind {
    if s.direction == "response" {
        MessageKind::Response
    } else {
        MessageKind::Request
    }
}

/// The Timeout field in milliseconds: fractional seconds, as the CLI takes
/// them; empty: none.
fn timeout_ms(text: &str) -> Result<Option<u64>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.parse::<f64>() {
        // Capped well below u64's range.
        Ok(secs) if secs.is_finite() && secs > 0.0 && secs <= 1e9 => {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // In range.
            let ms = (secs * 1000.0).round().max(1.0) as u64;
            Ok(Some(ms))
        }
        _ => Err("Timeout: a positive number of seconds, or empty for none"),
    }
}

/// A column whose cells show `cell` of each row; `ticking` ones are updated
/// every second.
fn column(title: &str, expand: bool, cell: CellText, ticking: bool) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let label = gtk::Label::builder().xalign(0.0).build();
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        item.set_child(Some(&label));
        if ticking {
            let (item, label) = (item.downgrade(), label.downgrade());
            glib::timeout_add_seconds_local(1, move || {
                let (Some(item), Some(label)) = (item.upgrade(), label.upgrade()) else {
                    return glib::ControlFlow::Break;
                };
                if let Some(row) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                    label.set_text(&cell(&row.borrow::<Row>()));
                }
                glib::ControlFlow::Continue
            });
        }
    });
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let (Some(row), Some(label)) = (
            item.item().and_downcast::<glib::BoxedAnyObject>(),
            item.child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };
        label.set_text(&cell(&row.borrow::<Row>()));
    });
    gtk::ColumnViewColumn::builder()
        .title(title)
        .factory(&factory)
        .expand(expand)
        .resizable(true)
        .build()
}

/// A cell's text, from its row.
type CellText = fn(&Row) -> String;

const COLUMNS: &[(&str, bool, CellText)] = &[
    ("#", false, |r| r.summary.id.to_string()),
    ("Direction", false, |r| r.summary.direction.clone()),
    ("Method", false, |r| r.summary.method.clone()),
    ("Host", false, |r| host(&r.summary.upstream).to_owned()),
    ("Target", true, |r| path(&r.summary.target).to_owned()),
    ("Status", false, |r| {
        r.summary.status.map(|c| c.to_string()).unwrap_or_default()
    }),
];

/// How long the message has waited: its age when listed, and since.
fn waiting(r: &Row) -> String {
    let held = Duration::from_millis(r.summary.age_ms) + r.listed.elapsed();
    format!("{} s", held.as_secs())
}

#[cfg(test)]
mod tests {
    use super::timeout_ms;

    #[test]
    fn the_timeout_takes_fractional_seconds_and_refuses_the_rest() {
        assert_eq!(timeout_ms(""), Ok(None));
        assert_eq!(timeout_ms(" 0.5 "), Ok(Some(500)));
        assert_eq!(timeout_ms("30"), Ok(Some(30_000)));
        assert_eq!(timeout_ms("0.0001"), Ok(Some(1)));
        for bad in ["0", "-1", "abc", "inf", "NaN", "1e20"] {
            assert!(timeout_ms(bad).is_err(), "{bad}");
        }
    }
}
