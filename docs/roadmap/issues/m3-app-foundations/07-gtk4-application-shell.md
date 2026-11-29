# GTK4 application shell

labels: type:feature, area:ui, platform:linux

## Goal

Create the Linux app skeleton.

## Tasks

- [ ] `hiccup-gtk` crate (gtk4-rs + libadwaita); app ID, icons, `.desktop` file
- [ ] Main window with tool navigation (Proxy, Repeater, Settings); project open/new
- [ ] Embedded control server so the CLI drives the GUI live (ADR 0004)

## Acceptance criteria

- [ ] The app launches on current Debian/Ubuntu and Fedora (x86_64, arm64)
- [ ] `hiccup proxy start` from a terminal updates the open app
- [ ] Built in CI on every pull request, as a required check (a job in `CI OK`); its build requirements in CONTRIBUTING
