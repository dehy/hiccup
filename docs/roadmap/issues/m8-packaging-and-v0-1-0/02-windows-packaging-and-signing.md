# Windows packaging and signing

labels: type:chore, area:release, platform:windows

## Goal

Distribute on Windows. The app carries the CLI, so installing the app is enough to get `hiccup`.

## Tasks

- [ ] Signed MSIX and MSI; a winget manifest; a standalone CLI zip
- [ ] Bundle the CLI as `hiccup.exe` next to `Hiccup.exe`, signed, built from the same commit
- [ ] In the app (Settings), "Install command-line tool": copies the bundled `hiccup.exe` to `%LOCALAPPDATA%\Programs\Hiccup\bin` and adds that folder to the user's PATH, without administrator rights. A copy, because symbolic links need Developer Mode and an MSIX's install folder changes with every version.
- [ ] Settings shows the tool's state: not installed, installed, out of date (its version differs from the app's), or another `hiccup` that runs first; it offers to install, update or uninstall. After an app update, the app offers to update an installed copy.

## Acceptance criteria

- [ ] Installers pass a SmartScreen/signature check
- [ ] After "Install command-line tool", `hiccup --version` in a new terminal prints the app's version; after an app update, "Update" brings it back to the app's version
