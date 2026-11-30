# macOS packaging, signing and notarization

labels: type:chore, area:release, platform:macos

## Goal

Distribute on macOS. The app and the CLI are separate downloads: each works without the other.

## Tasks

- [ ] Universal binaries of the app and the CLI; codesign + notarize both in CI (secrets documented)
- [ ] The app: a `.dmg` attached to the GitHub release, and a cask in the project's Homebrew tap (`brew install --cask dehy/tap/hiccup-app`: a formula and a cask with one name are ambiguous)
- [ ] The CLI: a formula in the same tap (`brew install dehy/tap/hiccup`), installing the release's binary; the release workflow updates the tap
- [ ] The app's Settings shows how to get the CLI (`brew install dehy/tap/hiccup`), with a button to copy the command, and links to the CLI docs

## Acceptance criteria

- [ ] A notarized `.dmg` opens without Gatekeeper warnings
- [ ] `brew install dehy/tap/hiccup` then `hiccup --version` prints the release's version; `brew uninstall` removes it; same for the cask and the app
