# macOS packaging, signing and notarization

labels: type:chore, area:release, platform:macos

## Goal

Distribute on macOS. The app carries the CLI, so installing the app is enough to get `hiccup`.

## Tasks

- [ ] Universal binary; codesign + notarize in CI (secrets documented); `.dmg`; Homebrew cask and a formula for the CLI
- [ ] Bundle the CLI as `Hiccup.app/Contents/MacOS/hiccup`: universal, signed and notarized with the app, built from the same commit
- [ ] In the app (Settings, and the Hiccup menu), "Install Command-Line Tool…": copies the bundled binary to `/usr/local/bin/hiccup`, asking for an administrator password, or to `~/.local/bin/hiccup` without one
- [ ] Settings shows the tool's state: not installed, installed, out of date (its version differs from the app's), or another `hiccup` that runs first (e.g. the Homebrew formula), with its path and version; it offers to install, update, replace or uninstall. After an app update, the app offers to update an installed copy.
- [ ] Uninstalling removes the copy: the Homebrew cask's `uninstall` deletes it. An app dragged to the Trash runs no code, so there the copy stays until Settings' "Uninstall" or by hand; the docs say so.

## Acceptance criteria

- [ ] A notarized `.dmg` opens without Gatekeeper warnings
- [ ] After "Install Command-Line Tool…", `hiccup --version` in a new terminal prints the app's version; after an app update, "Update" brings it back to the app's version; `brew uninstall --cask hiccup` removes it
