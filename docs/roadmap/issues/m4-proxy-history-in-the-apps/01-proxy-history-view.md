# Proxy history view

labels: type:feature, area:ui, platform:macos, platform:windows, platform:linux

## Goal

Browse and filter captured traffic in the three apps. macOS leads; the feature is done when all three have it.

## Tasks

- [ ] A virtualized list over paginated core queries: SwiftUI `Table` (macOS), `ListView`/`ItemsRepeater` (Windows), `GtkColumnView` (Linux)
- [ ] Filter bar (host, method, status, MIME, search, scope); live updates from events
- [ ] Context menu: send to Repeater, copy as raw/curl, add host to scope

## Acceptance criteria

- [ ] Smooth scrolling with 100k items on each OS
- [ ] The history rows of `docs/parity.md` pass on macOS, Windows and Linux
