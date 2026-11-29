# ADR 0008: C# bindings with uniffi-bindgen-cs

- **Status:** Accepted
- **Date:** 2026-11-29

## Context

The Windows app is WinUI 3 in C# (ADR 0001). It calls the core through the frontend API of ADR 0007: one typed async function per method, events through a callback interface. ADR 0001 picked `uniffi-bindgen-cs` and named a C ABI with P/Invoke as the fallback, to be decided by a spike (#25).

The spike built both, on macOS with the .NET 10 SDK and a `net8.0` target. Each one ran the same smoke test as the Swift package: start the proxy, receive `proxy.state`, send a Repeater request and get its exact bytes back, get a typed error. Both were also published with NativeAOT.

## The two prototypes

**UniFFI, `uniffi-bindgen-cs` (NordSecurity), v0.12.0+v0.32.0.**

- Generated from the `hiccup-ffi` library as it is: two C# files, about 11,000 lines, nothing written by hand.
- Methods are `Task`s, records are C# records with the API's defaults, the events are a C# interface, and errors are `HiccupException.Failed` with the code.
- Calls go through `[LibraryImport]`. NativeAOT publish works, with no trimming or AOT warnings.
- The generated code builds warning-free with `Nullable` on and warnings as errors.
- Its prototype is `windows/Smoke`, run on macOS locally and on Windows in CI.

**C ABI with P/Invoke, JSON payloads.**

- Generating a C function per method would mean writing, by hand, the conversion of every record across the boundary. So the spike built the smallest form of this route instead: five C functions (`open`, `call`, `cancel`, `subscribe`, `close`) that carry the control API's JSON.
- It took 99 lines of Rust and 71 of C# (`[LibraryImport]`, `[UnmanagedCallersOnly]` function pointers, a `TaskCompletionSource` per call). NativeAOT publish also works.
- Cancellation works: a `CancellationToken` aborts the call in the core, and a cancelled `repeater.send` records nothing.
- The results are untyped JSON. C# would need its own model of every type, and that model follows the wire, not the Rust types. For example, `RepeaterSendItem` flattens its summary in JSON, so the C# side read `status` in the wrong place on the first try.

## Decision

The Windows app uses `uniffi-bindgen-cs`.

- **One set of types.** Swift and C# get the same records, enums and errors, generated from `hiccup_control::api` (ADR 0007). Nothing in C# can drift from the core, and adding a method costs no C# code.
- **Fit for the app.** `Task`-based async, callbacks from the core's threads, NativeAOT and trimming, .NET 8 or later.
- **Maintained.** NordSecurity maintains it: one release per UniFFI version (v0.12.0 for 0.32, in November 2026), and pull requests active this month.

How it is used:

- **UniFFI version.** The generator targets one UniFFI version, and bindings generated for one version don't load a library built with another. The workspace pins `uniffi` to the version the generator supports (`=0.32.2` today), and the Swift bindings follow the same pin. `scripts/build-csharp.sh` pins the generator by commit. Moving to a newer UniFFI waits for a `uniffi-bindgen-cs` release.
- **No `uniffi(default)` on byte fields.** The generator writes `Array.Empty<byte>()` as a parameter default, which C# rejects. The one such field, `MessageParseParams.raw`, was required over JSON-RPC anyway, and now is in the bindings too.
- **Packaging (#26).** The bindings are generated at build time and not committed, like the Swift ones. `scripts/build-csharp.sh` builds the `Hiccup` NuGet package (`windows/Hiccup`): an assembly of the bindings, public (`access_modifier = "public"` in `windows/Hiccup/uniffi.toml`), and the native library under `runtimes/<rid>/native/` for each target, `win-x64` and `win-arm64` for the app. .NET loads the one for the running platform. `windows/nuget.config` takes `Hiccup` only from the local build.

## Consequences

- **C# cannot cancel a call yet.** The generated async methods take no `CancellationToken` and never call UniFFI's future-cancel function, so a C# `Task` runs to its end. The only call that can wait long today is `repeater.send`. Before the Windows Repeater gets its stop button (M6), one of these lands:
  - cancellation support in `uniffi-bindgen-cs`, upstream: it means calling `rust_future_cancel` when a token fires;
  - or an explicit cancel in `hiccup-ffi`, e.g. a cancellable object passed to `repeater_send`.

  ADR 0007's async model is otherwise unchanged.
- **The generator is a dependency outside Mozilla's UniFFI.** If it stalls, the fallback is the C ABI above. Its prototype showed that route works, but it costs a hand-written model of every type in C#.
- `hiccup-ffi` stays the one binding crate for Swift and C#.
