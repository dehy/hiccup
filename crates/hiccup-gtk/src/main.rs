// SPDX-License-Identifier: AGPL-3.0-or-later

//! `hiccup-gtk`: the Linux app. A window per project, each one a Hiccup
//! instance that the CLI can drive (ADR 0004).

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod history;
#[cfg(target_os = "linux")]
mod intercept;
#[cfg(target_os = "linux")]
mod message;
#[cfg(target_os = "linux")]
mod project;

#[cfg(target_os = "linux")]
fn main() -> gtk::glib::ExitCode {
    app::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("hiccup-gtk is the Linux app: on this OS, use the native app or the CLI");
    std::process::ExitCode::FAILURE
}
