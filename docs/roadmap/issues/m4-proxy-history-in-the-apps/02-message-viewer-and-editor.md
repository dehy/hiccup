# Message viewer and editor

labels: type:feature, area:ui, platform:macos, platform:windows, platform:linux

## Goal

Inspect and edit HTTP messages in the three apps, with the exact bytes. The intercept pane and Repeater reuse it.

## Tasks

- [ ] Raw view with HTTP syntax highlighting, headers table, hex view: an `NSTextView`-based editor (macOS), a `RichEditBox`-based one (Windows), GtkSourceView (Linux)
- [ ] Read-only and editable modes; the editor keeps exact bytes, including CR/LF and non-UTF-8

## Acceptance criteria

- [ ] On each OS, editing then sending keeps bytes exactly (test via the core)
