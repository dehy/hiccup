# Linux packaging

labels: type:chore, area:release, platform:linux

## Goal

Distribute on Linux. The app and the CLI are separate downloads: each works without the other.

## Tasks

- [ ] The app: a Flatpak (Flathub-ready manifest) and an AppImage, attached to the GitHub release
- [ ] The CLI: `.deb` and `.rpm` packages (cargo-deb / cargo-generate-rpm) attached to the release
- [ ] An apt repository (Debian, Ubuntu, Kali) and a dnf repository (Fedora, RHEL-like), signed with a project key, so that updates come with the system's; decide where they are hosted, and document the key and its rotation
- [ ] The release workflow attaches the artifacts and publishes the packages to both repositories
- [ ] The app's Settings shows how to get the CLI (the apt and dnf commands, chosen from the host's `os-release`: `/run/host/os-release` inside the Flatpak, and a link to the repository setup), with a button to copy the command

## Acceptance criteria

- [ ] Artifacts install and run on current Debian/Ubuntu, Fedora and Kali
- [ ] After adding the repository, `apt install hiccup` / `dnf install hiccup` installs the CLI, and an upgrade brings the next release
