# macOS packaging, signing and notarization

labels: type:chore, area:release, platform:macos

## Goal

Distribute on macOS. The app carries the CLI, so installing the app is enough to get `hiccup`.

## Tasks

- [ ] Universal binary; codesign + notarize in CI (secrets documented); `.dmg`; Homebrew cask and a formula for the CLI
- [ ] Bundle the CLI as `Hiccup.app/Contents/MacOS/hiccup`: universal, signed and notarized with the app, built from the same commit
- [ ] In the app (Settings, and the Hiccup menu), "Install Command-Line Tool…": links `/usr/local/bin/hiccup` to the bundled binary, asking for an administrator password, or `~/.local/bin/hiccup` without one. A link follows the app's updates, so there is nothing to update by hand.
- [ ] Settings shows the tool's state: not installed, installed, or another `hiccup` that runs first (e.g. the Homebrew formula), with its path and version; it offers to install, replace or uninstall the link

## Acceptance criteria

- [ ] A notarized `.dmg` opens without Gatekeeper warnings
- [ ] After "Install Command-Line Tool…", `hiccup --version` in a new terminal prints the app's version, and still does after the app is updated
