# WinUI 3 application shell

labels: type:feature, area:ui, platform:windows

## Goal

Create the Windows app on top of the C# bindings.

## Tasks

- [ ] Windows App SDK project; app ID and icons
- [ ] NavigationView shell (Proxy, Repeater, Settings); project open/new
- [ ] Embedded control server (CLI drives the GUI over a named pipe)

## Acceptance criteria

- [ ] The app launches on Windows 10 1809+ and 11 (x64, arm64)
- [ ] `hiccup proxy start` from a terminal updates the open app
- [ ] Built in CI on every pull request, as a required check (a job in `CI OK`); its build requirements in CONTRIBUTING
