# ADR 0007: One frontend API, three transports

- **Status:** Accepted
- **Date:** 2026-11-28

## Context

Four frontends use the core: the CLI, a SwiftUI app, a WinUI 3 app and a GTK4 app (ADR 0001), all built together, feature by feature ([roadmap](../../ROADMAP.md)). If each one gets its own API, they drift, and protocol logic leaks into three UI languages. The FFI has to support async calls and event streams (ADR 0001). The CLI drives a running app over the control API (ADR 0004), so a CLI and an app of different versions must agree on what they say.

## Decision

### One API

The control API is the API of every frontend: its methods, parameters, results and notifications in `hiccup_control::api`, documented in the [reference](../control-api.md). Its types are the view-models. The core computes them, and frontends render them:

| View | View-model |
|------|------------|
| History row | `HistorySummary` (`history.list`) |
| Exchange, message bytes | `HistoryItem` (`history.show`) |
| Message view: raw, headers, hex | the bytes, plus `MessageView` (`message.parse`): where the start line, each header, the body, bytes after the message and each anomaly are |
| Intercept item | `PendingSummary` (`intercept.list`, `intercept.pending`), `PendingItem` (`intercept.show`) |
| Repeater tab | `RepeaterTab` (`repeater.show`), `RepeaterSendSummary` and `RepeaterSendItem` (`repeater.send`, `repeater.history`) |
| Settings | `ProxyStatus`, `InterceptStatus`, `ScopeRules` |

Frontends do not parse HTTP, filter history or rewrite messages. When a view needs something computed, it becomes a method, so every frontend gets the same answer. `message.parse` is one: it returns byte ranges, so the bytes are never sent twice. The hex view is only rendering, from the bytes.

A method that only serves a view, such as `message.parse`, needs no CLI command. ADR 0004's parity rule is about user features, and the CLI shows bytes as they are.

### Three transports, no logic in them

- **JSON-RPC** over a local socket or named pipe: the CLI, scripts and other processes (ADR 0004). Every app also serves it, so that the CLI drives the open app.
- **UniFFI** (`hiccup-ffi`): Swift and C#. Each method is a typed async function over the same types, and the notifications arrive through a callback interface. The bindings are generated, and built with the app from the same commit.
- **Rust**: the GTK app links the core and calls it directly.

The core gives each method a typed async function on `Instance`. The JSON-RPC dispatcher, the UniFFI functions and the GTK app all call these functions, and none of them adds behaviour. In Rust and in the bindings, message bytes are byte arrays; only the JSON wire encodes them in base64. This conversion comes with the UniFFI bindings (#24).

### Async model

- Every method is async. Apps call it from the UI thread and await it: Swift `async`/`await`, C# `Task`, and `glib::spawn_future_local` in GTK. The core runs on its own Tokio runtime, never on the UI thread.
- The core sends events from its own threads. Apps move them to the UI thread themselves.
- A call is cancelled by dropping it. That covers a Swift `Task` cancelled, a C# `CancellationToken` (not yet: see [ADR 0008](0008-csharp-bindings.md)), and a GTK future dropped. A cancelled `repeater.send` closes its connection and records nothing. Over JSON-RPC, a client stops waiting by closing the connection. A cancel method comes when a client needs one; today Ctrl+C ends the CLI.

### Events

- **Same events everywhere.** Every transport delivers the same notifications in the same order. Over JSON-RPC they come after `events.subscribe`; in process, `Notifier::subscribe` returns a receiver of the same stream.
- **Small payloads.** A notification carries IDs and small summaries. A view fetches the details when it shows them, for example `history.show` for the selected row.
- **Bounded buffer.** A subscriber that falls behind learns how many events it missed: `events.lagged` over JSON-RPC, then the connection closes; in process, the receiver returns `Lagged`. It then catches up by listing again: `history.list` with `after`, `intercept.list`, `repeater.list`, `proxy.status`.
- **Bursts.** Apps coalesce them. For example, they turn many `history.recorded` events into one `history.list` per frame, with `after` set to the newest row shown.

### Versioning

- **Control API.** `instance.info` gives `api_version` as `MAJOR.MINOR`, and clients refuse an instance with another major version.
  - A minor version only adds methods, optional parameters, result fields and notifications. Clients ignore fields and notifications they don't know.
  - Removing, renaming or changing the meaning of anything takes a new major version.
  - The API stays `1.0` and may still change until v0.1.0. From v0.1.0 on, every release follows these rules, and the CHANGELOG records each version change.
- **The CLI and an app.** When their versions differ, they talk over JSON-RPC, so the control API's rules cover them. The CLI's `--json` output is the API's results, and is stable the same way (ADR 0004).
- **FFI.** The bindings have no version of their own: they are built from the same commit as the core and ship inside the same app. Nothing outside the app uses them, so `hiccup-ffi` makes no stability promise.

## Review against the views

Wireframes of the three views, each checked against the API. Each gap found was closed in the pull request of this ADR.

### History

```
┌ Filter: host [app.example.com] method [ ] status [ ] mime [ ] search [      ] ☐ in scope ┐
│  ID   METHOD  STATUS   SIZE    TIME  URL                                                 │
│  412  POST    500      1.2 kB  87ms  https://app.example.com/api/login         ✎ edited  │
│  411  GET     200      5.3 kB  12ms  https://app.example.com/                            │
├──────────────────────────────────────────┬───────────────────────────────────────────────┤
│ Request  [Raw | Headers | Hex]           │ Response  [Raw | Headers | Hex]               │
│ POST /api/login HTTP/1.1                 │ HTTP/1.1 500 Internal Server Error            │
│ Host : app.example.com  ⚠ space before : │ Content-Type: text/html                       │
└──────────────────────────────────────────┴───────────────────────────────────────────────┘
```

- **Columns:** `HistorySummary` has every column, the flags (edited, truncated, error) and the MIME type.
- **Filter bar:** the parameters of `history.list`.
- **Viewer:** the bytes from `history.show`, with the parts and anomalies from `message.parse`.
- **Gap, closed:** live rows. `exchange.*` events carry the proxy's exchange ID, and the row is written later. The new `history.recorded` notification gives the row's ID once it is written. With the new `after` parameter, `history.list` returns only the rows newer than the newest one shown, filters applied by the core.
- **Gap, closed:** headers and highlighting needed a parser in each app. `message.parse` gives them.

### Intercept

```
┌ Intercept: [● Requests] [○ Responses]   Rules: host *.example.com · POST   [Forward all] ┐
│  ID  DIR       METHOD  AGE   TARGET                                                      │
│  7   request   POST    2.4s  https://app.example.com/api/login                           │
├──────────────────────────────────────────────────────────────────────────────────────────┤
│ POST /api/login HTTP/1.1   (editor: the message view, editable)                          │
│ [Forward ⏎]  [Drop ⌫]                                                                    │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

- **Toggles and rules:** `intercept.status` and `intercept.set`.
- **Queue:** `intercept.list`, kept up to date by `intercept.pending` and `intercept.resolved`.
- **Editor:** `intercept.show`, then `intercept.forward` with `raw`, and `message.parse` as the user types (the head may be incomplete).
- No gap.

### Repeater

```
┌ [GET /one] [items, page 2] [+] ──────────────────────────────────────────────────────────┐
│ Target [https://app.example.com:443]  ☐ Content-Length  Redirects [never ▾]  [Send] [■]  │
├──────────────────────────────────────────┬───────────────────────────────────────────────┤
│ Request (editor)                         │ Response   200 · 5.3 kB · 87 ms               │
│ GET /api/items?page=2 HTTP/1.1           │ DNS 2 · connect 11 · TLS 23 · TTFB 48 ms      │
│                                          │ ◀ ▶ history (3 of 12)                         │
└──────────────────────────────────────────┴───────────────────────────────────────────────┘
```

- **Tabs:** `repeater.list`, `repeater.new`, `repeater.update`, `repeater.close`.
- **Target, helpers, Send:** `repeater.update`, then `repeater.send`. The stop button cancels the call (see the async model).
- **Timings and helpers applied:** `RepeaterSendSummary`.
- **History arrows:** `repeater.history`, then `repeater.history_show`, then `repeater.update` with that request.
- No gap.

## Consequences

- One reference documents every frontend's API, and its tests cover all of them.
- An app is a client like the CLI: what an app shows, a script can get with `--json`.
- Each method needs its typed function in the core and its UniFFI export. A test that checks every documented method has an export keeps them in step (#24).
- Byte fields travel as base64 only over JSON-RPC. In process, they cost no encoding.
