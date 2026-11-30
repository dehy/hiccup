# Hiccup Roadmap

This document describes where Hiccup is going and in which order. Each milestone maps 1:1 to a GitHub Milestone. Its issues are drafted in [`docs/roadmap/issues/`](docs/roadmap/issues/), and [`scripts/github-bootstrap.sh`](scripts/github-bootstrap.sh) pushes them to GitHub.

## Vision

Hiccup is a free, open source, cross-platform toolkit for web application security testing. It starts with the two tools pentesters use most: an **intercepting proxy** and a **Repeater**.

## Principles

1. **Wire fidelity.** What you see is what was sent. Hiccup never silently normalizes requests or responses: it keeps header order, header case and malformed messages as they were (see [ADR 0003](docs/adr/0003-raw-http-fidelity.md)).
2. **Thin native frontends, fat core.** All logic lives in the Rust core. Each OS gets a truly native UI that only renders view-models (see [ADR 0001](docs/adr/0001-architecture-native-frontends.md)).
3. **Entirely controllable from the CLI.** Every feature is reachable from the `hiccup` CLI, and the CLI can drive a running instance (headless daemon or GUI) over a local control API. A feature is not done until it works from the CLI (see [ADR 0004](docs/adr/0004-cli-control-plane.md)).
4. **Cross-platform from day one.** CI runs on Linux, macOS and Windows for every change.
5. **Local and private.** No telemetry and no cloud dependency. Your traffic stays on your machine.

## Milestones

| #  | Milestone | Goal | Exit criteria | Release | Status |
|----|-----------|------|---------------|---------|--------|
| M0 | [Foundations](docs/roadmap/issues/m0-foundations/) | Workspace, CI, community health files | CI green on Linux, macOS, Windows | — | ✅ Done |
| M1 | [Proxy core](docs/roadmap/issues/m1-proxy-core/) | Headless HTTP/1.1 + HTTPS MITM proxy with history, intercept and CLI control API | curl and a browser work through the proxy, driven entirely by the CLI, on all 3 OSes | — | ✅ Done |
| M2 | [Repeater core](docs/roadmap/issues/m2-repeater-core/) | Headless raw request sender with persisted tabs | Replaying a captured request is byte-identical, which tests verify | — | ✅ Done |
| M3 | [App foundations](docs/roadmap/issues/m3-app-foundations/) | Core API for Swift and C#; SwiftUI, WinUI 3 and GTK4 app shells; the parity contract | The three apps launch, open a project and follow the CLI; CI builds all three | — | Planned |
| M4 | [Proxy history in the apps](docs/roadmap/issues/m4-proxy-history-in-the-apps/) | History list, filters and message viewer/editor in the three apps | The history rows of `docs/parity.md` pass on all 3 OSes | — | Planned |
| M5 | [Intercept in the apps](docs/roadmap/issues/m5-intercept-in-the-apps/) | The intercept pane in the three apps | The intercept rows pass on all 3 OSes | — | Planned |
| M6 | [Repeater in the apps](docs/roadmap/issues/m6-repeater-in-the-apps/) | Repeater tabs in the three apps | The repeater rows pass on all 3 OSes | — | Planned |
| M7 | [Settings and CA onboarding](docs/roadmap/issues/m7-settings-and-ca-onboarding/) | Proxy, scope and upstream settings; CA install guidance and helpers | A new user proxies HTTPS in a browser from in-app guidance, on all 3 OSes | — | Planned |
| M8 | [Packaging and v0.1.0](docs/roadmap/issues/m8-packaging-and-v0-1-0/) | Signed packages for the apps and the CLI | Parity checklist passes on all 3 OSes; signed `.dmg`, MSIX/MSI, Flatpak/AppImage/.deb/.rpm | **v0.1.0** | Planned |

The three apps are built together, one feature at a time. M3 lays the bases on every OS; each of M4 to M7 brings one CLI feature to the three apps. macOS (Apple silicon, the primary development platform) gets each feature first, then Windows, then Linux, and a milestone is done when all three have it. Once the apps reach parity with the CLI (v0.1.0), a new feature is done only when it works from the CLI and in the three apps. The core is cross-platform from M0, so the headless CLI works on all three OSes before the apps do.

### M0: Foundations
Cargo workspace (`hiccup-core`, `hiccup-http`, `hiccup-proxy`, `hiccup-store`, `hiccup-control`, `hiccup-cli`; `hiccup-ffi` arrives with M3), MSRV policy, rustfmt/clippy/cargo-deny, a GitHub Actions matrix (ubuntu/macos/windows), CONTRIBUTING, Code of Conduct, SECURITY policy, issue/PR templates, Conventional Commits + DCO, CHANGELOG, and the release process.

### M1: Proxy core (headless)
HTTP/1.1 listener (absolute-form + `CONNECT`), raw-preserving HTTP/1.1 codec, CA generation/persistence/export, per-host leaf certificates with an LRU cache, upstream TLS options (skip verification, SNI override), an intercept queue (forward/drop/edit, per direction), history in SQLite, scope rules, an event stream API, the **local control API** (JSON-RPC over Unix socket / named pipe) with the `hiccup serve` daemon and instance discovery, `hiccup proxy …`, `hiccup intercept …` and `hiccup history …` commands with `--json`, and integration tests.

### M2: Repeater core (headless)
A raw sender that writes the exact bytes; target separate from the `Host` header; optional Content-Length auto-update; redirect policy; timing and size metrics; persisted tabs with per-tab history; "send to Repeater" from proxy history; `hiccup repeater …` commands over the control API.

### M3: App foundations
A frontend-facing core API and view-models designed for the three apps at once; UniFFI bindings and a Swift package; a spike to choose the C# binding strategy, then the C# bindings; the SwiftUI, WinUI 3 and GTK4 (`hiccup-gtk`, gtk4-rs + libadwaita) app shells, each with an embedded control server so the CLI drives the open app; `docs/parity.md`, the list of every feature with its CLI command and its place in each app; unsigned app builds in CI on every pull request.

### M4: Proxy history in the apps
A virtualized history list over paginated core queries, with filters and live updates; a request/response viewer and editor (raw/headers/hex) that keeps the exact bytes, reused by the intercept pane and Repeater.

### M5: Intercept in the apps
Intercept toggles and rules per direction, the pending queue, forward/drop/edit, keyboard shortcuts.

### M6: Repeater in the apps
Tabs, request editor, response viewer, target bar, send/cancel, history navigation, helper toggles and timings.

### M7: Settings and CA onboarding
Listener, upstream TLS, intercept rule and scope settings; CA export with install guidance for each OS and browser; a CA install helper on Windows.

### M8: Packaging and v0.1.0
A universal binary, signed and notarized `.dmg` and a Homebrew cask on macOS; signed MSIX/MSI and a winget manifest on Windows; Flatpak, AppImage, `.deb` and `.rpm` on Linux. Each app carries the CLI and can copy `hiccup` onto the PATH from its settings, and the CLI also ships on its own. The parity checklist is run on every OS. Ends with **v0.1.0**, for the three apps and the CLI at once.

## Backlog (after M8, unordered)

Each item becomes its own milestone when it is scheduled.

- HTTP/2 (proxy + repeater)
- WebSockets interception and history
- Match & replace rules
- Upstream HTTP/SOCKS proxy chaining
- Legacy TLS (1.0/1.1) to upstream servers, through an optional OpenSSL backend (rustls implements TLS 1.2 and 1.3 only)
- Invisible (transparent) proxy mode
- Decoder (encode/decode/hash)
- Comparer (diff of requests/responses)
- Intruder-style fuzzer
- Sequencer (token randomness analysis)
- Passive scanner
- Extension API (WASM plugins)
- MCP server (`hiccup mcp`), a thin adapter over the control API for agents that only call tools; the CLI and the agent skill cover agents with a shell today
- Project import/export (HAR, raw)

## Changing the roadmap

Open an issue labelled `type:roadmap` to propose changes. An architecture-level change also needs a new ADR in [`docs/adr/`](docs/adr/).
