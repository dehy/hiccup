# Linux packaging

labels: type:chore, area:release, platform:linux

## Goal

Distribute the app and CLI on Linux. Every package that has the app also has `hiccup`.

## Tasks

- [ ] Flatpak manifest (Flathub-ready), AppImage, `.deb` and `.rpm` (cargo-deb / cargo-generate-rpm)
- [ ] Bundle the CLI with the app, built from the same commit. The `.deb` and `.rpm` install it as `/usr/bin/hiccup`.
- [ ] In the app (Settings), "Install command-line tool", for the Flatpak and the AppImage: writes `~/.local/bin/hiccup`, a script running `flatpak run --command=hiccup <app id>` for the Flatpak, a copy of the bundled binary for the AppImage. Settings shows the tool's state like on macOS and Windows; with a `.deb` or `.rpm`, it says the package installed it.
- [ ] Check that the Flatpak's `hiccup` and app share the instance registry, and that a `hiccup` outside the sandbox can reach the app (or document that it cannot)
- [ ] Release workflow attaches the artifacts

## Acceptance criteria

- [ ] Artifacts install and run on current Debian/Ubuntu, Fedora and Kali
- [ ] With each package, `hiccup --version` in a new terminal prints the app's version, after the in-app install where one is needed
