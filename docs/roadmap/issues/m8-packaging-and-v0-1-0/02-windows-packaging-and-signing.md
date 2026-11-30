# Windows packaging and signing

labels: type:chore, area:release, platform:windows

## Goal

Distribute on Windows. The app and the CLI are separate downloads: each works without the other.

## Tasks

- [ ] The app: a signed MSIX and MSI attached to the GitHub release, and a winget package (`winget install Dehy.Hiccup`)
- [ ] The CLI: a signed `hiccup.exe` in a zip attached to the release, and a winget package of its own (`winget install Dehy.HiccupCLI`), as a portable package: winget puts it on the PATH and removes it on uninstall
- [ ] The release workflow opens the winget-pkgs pull requests for both
- [ ] The app's Settings shows how to get the CLI (`winget install Dehy.HiccupCLI`), with a button to copy the command, and links to the CLI docs

## Acceptance criteria

- [ ] Installers pass a SmartScreen/signature check
- [ ] `winget install Dehy.HiccupCLI` then, in a new terminal, `hiccup --version` prints the release's version; `winget uninstall` removes it
