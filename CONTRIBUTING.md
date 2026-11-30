# Contributing to Hiccup

Thanks for your interest in Hiccup! This document explains how to set up a development environment and how changes get merged.

By participating you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md). For security issues, read [SECURITY.md](SECURITY.md) and **do not** open a public issue.

## Ways to contribute

- Report bugs and request features with the [issue forms](https://github.com/dehy/hiccup/issues/new/choose).
- Pick an issue from the current [milestone](ROADMAP.md). Comment on it first, so we can avoid duplicate work.
- Improve the documentation.
- Propose roadmap or architecture changes. Open a `type:roadmap` issue; an architecture change also needs an ADR (see below).

## Development setup

You need a Rust toolchain installed with [rustup](https://rustup.rs). The repository's `rust-toolchain.toml` selects the right toolchain and components automatically.

| OS      | Extra requirements |
|---------|--------------------|
| Linux   | A C toolchain (`build-essential` on Debian/Ubuntu/Kali, `gcc` on Fedora) |
| macOS   | Xcode Command Line Tools (`xcode-select --install`) |
| Windows | Visual Studio Build Tools with the "Desktop development with C++" workload |

The native apps add per-OS requirements. On macOS, the Swift package in `apple/` needs Xcode and both Mac targets:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
scripts/build-apple.sh --debug        # the XCFramework and the Swift bindings, generated
swift test --package-path apple
scripts/build-mac-app.sh --debug      # apple/build/Hiccup.app, universal and unsigned
scripts/test-mac-app.sh               # launches it and drives it from the CLI (CI: --launch-only)
```

`apple/build/Hiccup.app/Contents/MacOS/HiccupApp path/to/project.hiccup` opens a project directly. To try the apps with a large history, fill a project first: `cargo run --release -p hiccup-store --example seed -- big.hiccup 100000`. The app registers as an instance named after the project file, so `hiccup --instance NAME …` drives it.

The C# package needs the .NET 8 SDK or later, on any OS: `scripts/build-csharp.sh --debug` builds the core for this machine, generates the bindings with `uniffi-bindgen-cs` (installed, pinned, under `target/tools`) and packs both into `windows/build/packages/`; then `dotnet run --project windows/Smoke` runs the smoke test against it ([ADR 0008](docs/adr/0008-csharp-bindings.md)). CI builds the package for Windows x64 and arm64 and runs the smoke test on both.

The Windows app (WinUI 3) builds on Windows 10 1809 or later, x64 or arm64, in Git Bash. It needs the .NET 8 SDK and Visual Studio 2022 or later (Community or Build Tools) with the "Windows application development" workload (Windows App SDK C# templates) and the C++ desktop tools for x64 and ARM64. Building the core for arm64 also needs clang, which `ring` uses: the "C++ Clang Compiler for Windows" component, with its `VC\Tools\Llvm\ARM64\bin` (or `x64\bin`) on the `PATH`.

```sh
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
scripts/build-windows-app.sh --debug    # windows/build/app/win-<arch>/Hiccup.exe, unpackaged; add x64 arm64 for both
cargo build -p hiccup-cli
scripts/test-windows-app.sh             # launches it and drives it from the CLI
```

`windows/build/app/win-arm64/Hiccup.exe path\to\project.hiccup` opens a project directly, as on macOS. CI builds the app for x64 and arm64 and drives each one from the CLI.

The Linux app (GTK4 and libadwaita, `crates/hiccup-gtk`) needs GTK 4.10 and libadwaita 1.4 or later with their development files: `libgtk-4-dev libadwaita-1-dev` on Debian and Ubuntu (24.04 or later), `gtk4-devel libadwaita-devel` on Fedora. On macOS and Windows the crate builds a stub, so `cargo build --workspace` needs no GTK there.

```sh
cargo build -p hiccup-gtk -p hiccup-cli    # target/debug/hiccup-gtk
scripts/test-linux-app.sh                  # launches it and drives it from the CLI
xvfb-run -a dbus-run-session -- scripts/test-linux-app.sh    # the same without a desktop (CI, a container)
```

`target/debug/hiccup-gtk path/to/project.hiccup` opens a project directly; launched again, it opens the project in the running app. CI builds the app on Ubuntu x64 and arm64 and drives it from the CLI, then runs the x64 build on Debian 13 and the current Fedora.

```sh
git clone https://github.com/dehy/hiccup.git
cd hiccup
cargo build
cargo test --workspace
cargo run -p hiccup-cli -- --help
```

Optional tools used by CI:

```sh
cargo install --locked cargo-deny cargo-llvm-cov
```

## Before you open a pull request

Run the same checks as CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo doc --workspace --no-deps          # with RUSTDOCFLAGS="-D warnings"
cargo deny check
```

Also check the following:

- **Tests:** new behaviour has tests, and bug fixes have a regression test.
- **CLI parity:** every user-visible feature must be reachable from the `hiccup` CLI ([ADR 0004](docs/adr/0004-cli-control-plane.md)), and a new command adds its row to [docs/parity.md](docs/parity.md).
- **Wire fidelity:** never normalize HTTP messages silently ([ADR 0003](docs/adr/0003-raw-http-fidelity.md)).
- **Changelog:** add an entry under `Unreleased` in [CHANGELOG.md](CHANGELOG.md) for user-visible changes.
- **License header:** every new source file starts with `// SPDX-License-Identifier: AGPL-3.0-or-later`.

## Fuzzing

The HTTP codec has [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz) targets in `fuzz/`. They need a nightly toolchain:

```sh
rustup toolchain install nightly
cargo install --locked cargo-fuzz
cd fuzz && cargo +nightly fuzz run parse_request -- -max_total_time=60
```

If you find a crash, add the input to the unit tests as a regression case. If it could be security-relevant, report it privately (see [SECURITY.md](SECURITY.md)).

## Commit messages

We use [Conventional Commits](https://www.conventionalcommits.org/):

```
<type>(<optional scope>): <summary in imperative mood>

<optional body explaining what and why>

Signed-off-by: Your Name <you@example.com>
```

Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`, `revert`. Scopes usually name a crate or area (`proxy`, `http`, `cli`, `tls`, …). Mark breaking changes with `!` (`feat(cli)!: …`) or with a `BREAKING CHANGE:` footer.

## Developer Certificate of Origin (DCO)

Hiccup does not use a CLA. Instead, every commit must be signed off to certify that you have the right to submit it under the project's license ([AGPL-3.0-or-later](LICENSE)), as described in the [Developer Certificate of Origin 1.1](https://developercertificate.org/).

Sign off by committing with `-s`:

```sh
git commit -s -m "fix(http): handle empty chunk extensions"
```

A CI check rejects pull requests that contain commits without a sign-off. To fix older commits, run `git rebase --signoff main`. Dependabot cannot sign off, so its own commits in the pull requests it opens are exempt.

## Pull request workflow

1. Fork the repository and create a branch from `main`, for example `feat/intercept-rules`.
2. Keep PRs focused. Unrelated refactors go in separate PRs.
3. Fill in the PR template, and link the issue (`Closes #123`).
4. CI must be green on Linux, macOS and Windows.
5. Merging needs at least one maintainer approval. We squash-merge, and the PR title becomes the commit message, so it must follow Conventional Commits too.

## Architecture Decision Records

Significant design decisions are recorded in [`docs/adr/`](docs/adr/). To propose a new one:

1. Copy the format of an existing ADR into `docs/adr/NNNN-short-title.md` (next free number).
2. Set the status to `Proposed`, and open a PR for discussion.
3. When it is accepted, set the status to `Accepted`. Never rewrite an accepted ADR: supersede it with a new one.

## Rust version policy (MSRV)

The minimum supported Rust version is the `rust-version` in [`Cargo.toml`](Cargo.toml), and CI checks it. Our target is to support **the latest stable Rust minus two minor releases**. Raising the MSRV is allowed in any minor release and is noted in the changelog. Day-to-day development uses the latest stable toolchain (`rust-toolchain.toml`).

## License

By contributing, you agree that your contributions are licensed under the [GNU Affero General Public License v3.0 or later](LICENSE).
