# Parity contract and app builds in CI

labels: type:chore, area:ui, area:ci

## Goal

Say what "at parity" means, and keep the three apps building from their first commit.

## Tasks

- [ ] `docs/parity.md`: every user feature, with its CLI command and its entry point in each app (macOS, Windows, Linux), and its state
- [ ] CI builds the SwiftUI app on macOS, the WinUI 3 app on Windows and the GTK4 app on Linux, unsigned, on every pull request
- [ ] CONTRIBUTING: the per-OS requirements to build the apps (Xcode, Windows App SDK, GTK4/libadwaita)

## Acceptance criteria

- [ ] `docs/parity.md` lists every feature the CLI has today; a pull request that adds a CLI feature adds its row
- [ ] The three app builds are required checks
