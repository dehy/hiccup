// SPDX-License-Identifier: AGPL-3.0-or-later

//! The application, its File actions and the welcome window.

use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::project;

/// The app ID, also the `.desktop` file's and the icon's name.
pub const APP_ID: &str = "io.github.dehy.hiccup";

/// Runs the app. `hiccup-gtk path/to/project.hiccup` opens that project; a
/// second launch opens its projects in the running app.
pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        add_actions(app);
    });
    app.connect_activate(|app| welcome(app).present());
    app.connect_open(|app, files, _| {
        let projects: Vec<PathBuf> = files
            .iter()
            .filter_map(gio::File::path)
            .filter(|p| p.extension().is_some_and(|e| e == "hiccup"))
            .collect();
        if projects.is_empty() {
            app.activate();
        }
        for path in projects {
            project::open(app, path);
        }
    });
    app.run()
}

/// File > New Temporary Project, New Project… and Open Project….
fn add_actions(app: &adw::Application) {
    let temporary = gio::ActionEntry::builder("temporary")
        .activate(|app: &adw::Application, _, _| show(app, app.active_window(), temporary()))
        .build();
    let new = gio::ActionEntry::builder("new")
        .activate(|app: &adw::Application, _, _| choose(app, true))
        .build();
    let open = gio::ActionEntry::builder("open")
        .activate(|app: &adw::Application, _, _| choose(app, false))
        .build();
    app.add_action_entries([temporary, new, open]);
    app.set_accels_for_action("app.temporary", &["<Control><Shift>n"]);
    app.set_accels_for_action("app.new", &["<Control>n"]);
    app.set_accels_for_action("app.open", &["<Control>o"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
}

/// The File menu, in a window's header bar.
pub fn menu_button() -> gtk::MenuButton {
    let menu = gio::Menu::new();
    menu.append(Some("New Temporary Project"), Some("app.temporary"));
    menu.append(Some("New Project…"), Some("app.new"));
    menu.append(Some("Open Project…"), Some("app.open"));
    gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main Menu")
        .menu_model(&menu)
        .primary(true)
        .build()
}

/// The window shown when no project is open.
fn welcome(app: &adw::Application) -> adw::ApplicationWindow {
    let buttons = gtk::Box::builder()
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    for (label, action) in [
        ("Temporary Project", "app.temporary"),
        ("New Project…", "app.new"),
        ("Open Project…", "app.open"),
    ] {
        let button = gtk::Button::builder()
            .label(label)
            .action_name(action)
            .build();
        buttons.append(&button);
    }
    let open = buttons.last_child().expect("three buttons");
    open.add_css_class("suggested-action");
    // Embedded: the icon theme has it only once the app is installed.
    let icon = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!(
        "../data/icons/hicolor/256x256/apps/io.github.dehy.hiccup.png"
    )))
    .ok();
    let page = adw::StatusPage::builder()
        .title("Hiccup")
        .description(
            "An intercepting proxy and Repeater. A project file keeps the history and the \
             repeater tabs. A temporary project is for trying something quickly, and is not kept.",
        )
        .child(&buttons)
        .build();
    page.set_paintable(icon.as_ref());
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&page));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Hiccup")
        .default_width(640)
        .default_height(480)
        .content(&content)
        .build();
    // How `show` tells it from a project window, to close it.
    window.set_widget_name("welcome");
    window.set_default_widget(Some(&open));
    window
}

/// A new project in the temporary directory, which the system empties on its
/// own. The random suffix keeps each one's instance name unique.
fn temporary() -> PathBuf {
    let id = glib::uuid_string_random();
    glib::tmp_dir().join(format!("temporary-{}.hiccup", &id[..8]))
}

/// Asks for a new project file to create, or an existing one to open.
fn choose(app: &adw::Application, new: bool) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        let owner = app.active_window();
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Hiccup projects"));
        filter.add_suffix("hiccup");
        let dialog = gtk::FileDialog::builder().default_filter(&filter).build();
        let chosen = if new {
            dialog.set_initial_name(Some("Untitled.hiccup"));
            dialog.save_future(owner.as_ref()).await
        } else {
            dialog.open_future(owner.as_ref()).await
        };
        if let Some(path) = chosen.ok().and_then(|f| f.path()) {
            show(&app, owner, with_extension(path));
        }
    });
}

/// Opens a project's window, and closes the welcome window it came from.
fn show(app: &adw::Application, owner: Option<gtk::Window>, path: PathBuf) {
    project::open(app, path);
    if let Some(welcome) = owner.filter(|w| w.widget_name() == "welcome") {
        welcome.close();
    }
}

/// `path` ending in `.hiccup`: the save dialog takes the name as typed.
fn with_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_some_and(|e| e == "hiccup") {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".hiccup");
    name.into()
}

#[cfg(test)]
mod tests {
    use super::with_extension;
    use std::path::PathBuf;

    #[test]
    fn a_saved_project_ends_in_hiccup() {
        assert_eq!(
            with_extension("/p/a.hiccup".into()),
            PathBuf::from("/p/a.hiccup")
        );
        assert_eq!(with_extension("/p/a".into()), PathBuf::from("/p/a.hiccup"));
        assert_eq!(
            with_extension("/p/a.b".into()),
            PathBuf::from("/p/a.b.hiccup")
        );
    }
}
