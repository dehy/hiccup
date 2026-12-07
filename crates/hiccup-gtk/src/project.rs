// SPDX-License-Identifier: AGPL-3.0-or-later

//! A project's window: its instance, served to the CLI, and the tools in a
//! sidebar.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;
use hiccup_control::api::{ProxyStartParams, ProxyStatus};
use hiccup_ffi::{Event, EventListener, Hiccup, HiccupError};
use tokio::sync::mpsc;

use crate::history::History;
use crate::intercept::Intercept;

/// Opens `path` in a new window, creating the project if needed.
pub fn open(app: &adw::Application, path: PathBuf) {
    let project = Rc::new(Project::new(&path));
    let stack = gtk::Stack::new();
    stack.add_titled(&project.view.page, Some("proxy"), "Proxy");
    stack.add_titled(&project.view.intercept, Some("intercept"), "Intercept");
    stack.add_titled(&project.view.history, Some("history"), "History");
    stack.add_titled(
        &planned("Repeater tabs come to the app in M6. <tt>hiccup repeater</tt> works today."),
        Some("repeater"),
        "Repeater",
    );
    stack.add_titled(
        &planned("Settings come to the app in M7. <tt>hiccup config</tt> works today."),
        Some("settings"),
        "Settings",
    );
    let shown = project.clone();
    stack.connect_visible_child_name_notify(move |stack| {
        // The CLI may have changed the rules since: read them again (#106).
        let intercept = shown.intercept.borrow().clone();
        if let (Some("intercept"), Some(intercept)) =
            (stack.visible_child_name().as_deref(), intercept)
        {
            glib::spawn_future_local(intercept.load());
        }
    });
    let sidebar = gtk::StackSidebar::builder()
        .stack(&stack)
        .width_request(180)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&sidebar);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    stack.set_hexpand(true);
    body.append(&stack);

    let header = adw::HeaderBar::new();
    header.pack_end(&crate::app::menu_button());
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&body));
    let title = path
        .file_stem()
        .map_or_else(|| "Hiccup".to_owned(), |s| s.to_string_lossy().into_owned());
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .default_width(1100)
        .default_height(640)
        .content(&content)
        .build();

    let toggled = project.clone();
    project.view.toggle.connect_clicked(move |_| {
        glib::spawn_future_local(toggled.clone().toggle_proxy());
    });
    let closing = project.clone();
    let app = app.clone();
    window.connect_close_request(move |_| {
        // The app stays up until the history is written, even once the
        // last window is gone.
        let hold = app.hold();
        let project = closing.clone();
        glib::spawn_future_local(async move {
            project.close().await;
            drop(hold);
        });
        glib::Propagation::Proceed
    });
    project.render();
    window.present();
    glib::spawn_future_local(project.open(path));
}

/// One open project, on the UI thread.
struct Project {
    /// The name the CLI selects it by: `hiccup --instance NAME …`.
    name: String,
    hiccup: RefCell<Option<Arc<Hiccup>>>,
    proxy: RefCell<Option<ProxyStatus>>,
    error: RefCell<Option<String>>,
    /// Why the CLI cannot drive this window, if it cannot.
    unserved: RefCell<Option<String>>,
    /// The CLI stopped the instance (`hiccup instance stop`).
    stopped: Cell<bool>,
    /// The History pane, once the project is open.
    history: RefCell<Option<Rc<History>>>,
    /// The Intercept page, once the project is open.
    intercept: RefCell<Option<Rc<Intercept>>>,
    view: View,
}

/// The Proxy pane's widgets.
struct View {
    page: adw::PreferencesPage,
    /// Holds the History pane once the project is open.
    history: gtk::Box,
    /// Holds the Intercept page once the project is open.
    intercept: gtk::Box,
    controls: adw::PreferencesGroup,
    state: adw::ActionRow,
    toggle: gtk::Button,
    terminal: gtk::Label,
    stopped: gtk::Label,
    error: gtk::Label,
}

impl Project {
    fn new(path: &Path) -> Self {
        let toggle = gtk::Button::builder().valign(gtk::Align::Center).build();
        let state = adw::ActionRow::builder().title("Proxy").build();
        state.add_suffix(&toggle);
        let terminal = gtk::Label::builder().selectable(true).build();
        let from_terminal = adw::ActionRow::builder().title("From a terminal").build();
        from_terminal.add_suffix(&terminal);
        let controls = adw::PreferencesGroup::new();
        controls.add(&state);
        controls.add(&from_terminal);
        let note = |class: &str| {
            let label = gtk::Label::builder().wrap(true).xalign(0.0).build();
            label.add_css_class(class);
            label
        };
        let stopped = note("dim-label");
        stopped.set_label(
            "The instance was stopped from the CLI. Close this window and open the project again.",
        );
        let error = note("error");
        let notes = adw::PreferencesGroup::new();
        notes.add(&stopped);
        notes.add(&error);
        let page = adw::PreferencesPage::new();
        page.add(&controls);
        page.add(&notes);
        Self {
            name: instance_name(path),
            hiccup: RefCell::default(),
            proxy: RefCell::default(),
            error: RefCell::default(),
            unserved: RefCell::default(),
            stopped: Cell::new(false),
            history: RefCell::default(),
            intercept: RefCell::default(),
            view: View {
                page,
                history: gtk::Box::new(gtk::Orientation::Vertical, 0),
                intercept: gtk::Box::new(gtk::Orientation::Vertical, 0),
                controls,
                state,
                toggle,
                terminal,
                stopped,
                error,
            },
        }
    }

    /// Opens the project, serves it to the CLI and follows its events.
    async fn open(self: Rc<Self>, path: PathBuf) {
        if let Err(e) = self.clone().start(path).await {
            *self.error.borrow_mut() = Some(e.to_string());
        }
        self.render();
    }

    async fn start(self: Rc<Self>, path: PathBuf) -> Result<(), HiccupError> {
        let data_dir =
            hiccup_ffi::default_data_dir().unwrap_or_else(|| glib::tmp_dir().display().to_string());
        let hiccup = Hiccup::new(
            self.name.clone(),
            data_dir,
            Some(path.display().to_string()),
        )?;
        *self.hiccup.borrow_mut() = Some(hiccup.clone());
        let (history, pane) = History::new(hiccup.clone());
        self.view.history.append(&pane);
        *self.history.borrow_mut() = Some(history);
        let (intercept, page) = Intercept::new(hiccup.clone());
        self.view.intercept.append(&page);
        glib::spawn_future_local(intercept.clone().load());
        *self.intercept.borrow_mut() = Some(intercept);
        let (events, mut received) = mpsc::unbounded_channel();
        let subscription = hiccup.subscribe(Arc::new(Listener(events)));
        let project = self.clone();
        // Ends when the instance closes: its runtime drops the listener.
        glib::spawn_future_local(async move {
            let _subscription = subscription;
            while let Some(event) = received.recv().await {
                match event {
                    Event::ProxyState { event } => {
                        *project.proxy.borrow_mut() = Some(event);
                        project.render();
                    }
                    Event::HistoryRecorded { .. } => project.refresh_history(),
                    Event::InterceptPending { .. } | Event::InterceptResolved { .. } => {
                        project.refresh_intercept();
                    }
                    Event::Lagged { .. } => {
                        project.refresh_history();
                        project.refresh_intercept();
                    }
                    _ => {}
                }
            }
        });
        *self.proxy.borrow_mut() = Some(hiccup.proxy_status().await?);
        // The window works without the CLI: a registry failure is a warning.
        let runtime_dir = std::env::var("HICCUP_RUNTIME_DIR").ok();
        if let Err(e) = hiccup.serve(runtime_dir).await {
            *self.unserved.borrow_mut() = Some(e.to_string());
        }
        glib::spawn_future_local(self.watch_stopped(hiccup));
        Ok(())
    }

    fn refresh_history(&self) {
        let history = self.history.borrow().clone();
        if let Some(history) = history {
            glib::spawn_future_local(history.refresh());
        }
    }

    fn refresh_intercept(&self) {
        let intercept = self.intercept.borrow().clone();
        if let Some(intercept) = intercept {
            glib::spawn_future_local(intercept.refresh());
        }
    }

    async fn toggle_proxy(self: Rc<Self>) {
        let Some(hiccup) = self.hiccup.borrow().clone() else {
            return;
        };
        *self.error.borrow_mut() = None;
        let running = self.proxy.borrow().as_ref().is_some_and(|p| p.running);
        let result = if running {
            hiccup.proxy_stop().await
        } else {
            hiccup
                .proxy_start(ProxyStartParams::default())
                .await
                .map(|r| r.proxy)
        };
        match result {
            Ok(proxy) => *self.proxy.borrow_mut() = Some(proxy),
            Err(e) => *self.error.borrow_mut() = Some(e.to_string()),
        }
        self.render();
    }

    /// Stops the proxy and the control server, and writes the history.
    async fn close(&self) {
        let hiccup = self.hiccup.borrow_mut().take();
        if let Some(hiccup) = hiccup {
            let _ = hiccup.close().await;
        }
    }

    async fn watch_stopped(self: Rc<Self>, hiccup: Arc<Hiccup>) {
        let _ = hiccup.stopped().await;
        let ours = self
            .hiccup
            .borrow()
            .as_ref()
            .is_some_and(|h| Arc::ptr_eq(h, &hiccup));
        if !ours {
            return; // closed by the window
        }
        drop(hiccup);
        self.close().await;
        self.stopped.set(true);
        self.render();
    }

    fn render(&self) {
        let view = &self.view;
        let stopped = self.stopped.get();
        view.controls.set_visible(!stopped);
        view.stopped.set_visible(stopped);
        let proxy = self.proxy.borrow();
        let running = proxy.as_ref().is_some_and(|p| p.running);
        view.state.set_subtitle(&match proxy.as_ref() {
            Some(p) if p.running => format!("Listening on {}", p.listen.join(", ")),
            _ => "Stopped".to_owned(),
        });
        view.toggle
            .set_label(if running { "Stop" } else { "Start" });
        view.toggle.set_sensitive(proxy.is_some());
        match self.unserved.borrow().as_ref() {
            Some(why) => {
                view.terminal.set_label(&format!("Unavailable: {why}"));
                view.terminal.remove_css_class("monospace");
                view.terminal.add_css_class("warning");
            }
            None => {
                view.terminal
                    .set_label(&format!("hiccup --instance {} proxy start", self.name));
                view.terminal.add_css_class("monospace");
            }
        }
        let error = self.error.borrow();
        view.error.set_label(error.as_deref().unwrap_or_default());
        view.error.set_visible(error.is_some());
    }
}

/// Hands the core's events, on its threads, to the UI thread.
struct Listener(mpsc::UnboundedSender<Event>);

impl EventListener for Listener {
    fn on_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

/// A pane that comes in a later milestone.
fn planned(markup: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(markup)
        .use_markup(true)
        .wrap(true)
        .margin_top(24)
        .margin_start(24)
        .margin_end(24)
        .xalign(0.0)
        .yalign(0.0)
        .build();
    label.add_css_class("dim-label");
    label
}

/// A registry name from the file name: letters, digits, `-` and `_`, at most
/// 32 characters. The same rule as the macOS and Windows apps.
fn instance_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let name: String = stem
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' => c,
            _ => '-',
        })
        .take(32)
        .collect();
    if name.is_empty() {
        "app".to_owned()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::instance_name;
    use std::path::Path;

    #[test]
    fn instance_names_follow_the_other_apps() {
        assert_eq!(instance_name(Path::new("/p/Smoke.hiccup")), "smoke");
        assert_eq!(instance_name(Path::new("/p/My Site!.hiccup")), "my-site-");
        assert_eq!(instance_name(Path::new("/p/Été 2026.hiccup")), "-t--2026");
        let long = format!("/p/{}.hiccup", "a".repeat(40));
        assert_eq!(instance_name(Path::new(&long)).len(), 32);
        assert_eq!(instance_name(Path::new("/")), "app");
    }
}
