# UniFFI bindings and Swift package

labels: type:feature, area:ffi, platform:macos

## Goal

Generate Swift bindings for the core.

## Tasks

- [ ] A typed async function on `Instance` for each control API method; the JSON-RPC dispatcher calls them (ADR 0007)
- [ ] Message bytes as byte arrays in the API types, base64 only on the JSON wire
- [ ] `hiccup-ffi` with UniFFI (proc-macro interface), exporting those functions; a test that every documented method is exported
- [ ] Async functions and callback interfaces for events
- [ ] Build an XCFramework (arm64 + x86_64) and a Swift Package

## Acceptance criteria

- [ ] A Swift smoke test starts a proxy, receives an event and sends a repeater request in CI on macOS
