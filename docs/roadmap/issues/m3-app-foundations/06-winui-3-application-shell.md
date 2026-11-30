# WinUI 3 application shell

labels: type:feature, area:ui, platform:windows

## Goal

Create the Windows app on top of the C# bindings.

## Tasks

- [x] Windows App SDK project; app ID and icons
- [x] NavigationView shell (Proxy, Repeater, Settings); project open/new
- [x] Embedded control server (CLI drives the GUI over a named pipe)

## Acceptance criteria

- [x] The app launches on Windows 10 1809+ and 11 (x64, arm64)
- [x] `hiccup proxy start` from a terminal updates the open app
- [x] Built in CI on every pull request, as a required check (a job in `CI OK`); its build requirements in CONTRIBUTING
