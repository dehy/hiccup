# Linux packaging

labels: type:chore, area:release, platform:linux

## Goal

Distribute the app and CLI on Linux. Every package that has the app also has `hiccup`.

## Tasks

- [ ] Flatpak manifest (Flathub-ready), AppImage, `.deb` and `.rpm` (cargo-deb / cargo-generate-rpm)
- [ ] Bundle the CLI with the app, built from the same commit. The `.deb` and `.rpm` install it as `/usr/bin/hiccup`.
- [ ] In the app (Settings), "Install command-line tool", for the Flatpak and the AppImage: copies the bundled binary to `~/.local/bin/hiccup`, as on macOS and Windows. Settings shows the tool's state and offers to install, update or uninstall it, like on macOS and Windows; with a `.deb` or `.rpm`, it says the package installed it.
- [ ] Check that the Flatpak can write the copy (it needs `--filesystem=~/.local/bin`), and that the binary runs outside the sandbox (it links the host's glibc) and can reach the app's instance, or document what does not work
- [ ] Uninstalling removes the CLI: the `.deb` and `.rpm` remove `/usr/bin/hiccup`. Removing a Flatpak or deleting an AppImage runs no code, so there the copy stays until Settings' "Uninstall" or by hand; the docs say so.
- [ ] Release workflow attaches the artifacts

## Acceptance criteria

- [ ] Artifacts install and run on current Debian/Ubuntu, Fedora and Kali
- [ ] With each package, `hiccup --version` in a new terminal prints the app's version, after the in-app install where one is needed
