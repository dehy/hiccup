# Feature parity

Every user feature, with its CLI command and where it is in each app. The three apps reach parity with the CLI at v0.1.0 ([roadmap](../ROADMAP.md)), and from then on a feature is done only when every column has it ([ADR 0004](adr/0004-cli-control-plane.md)).

A cell gives the app's entry point once the feature works there, or the milestone that brings it. "CLI only" means the feature has no place in an app, and says what the app does instead.

**A pull request that adds a CLI command adds its row.** A test (`every_command_has_a_parity_row` in `crates/hiccup-cli`) fails when a command is missing from this page.

## Projects and instances

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Open or create a project | `--project FILE`, `hiccup config set project FILE` | File > New Project…, File > Open Project…, or a path given at launch | File > New Project…, File > Open Project…, or a path given at launch | Main menu > New Project…, Open Project…, or a path given at launch |
| A temporary project, to try something quickly | `hiccup serve --project "$(mktemp -d)/t.hiccup"` | File > New Temporary Project, or Temporary Project on the welcome window | File > New Temporary Project (Ctrl+Shift+N), or Temporary Project on the welcome window | Main menu > New Temporary Project (Ctrl+Shift+N), or Temporary Project on the welcome window |
| Run an instance the CLI drives | `hiccup serve` | Every project window | Every project window | Every project window |
| List and stop running instances | `hiccup instance list`, `hiccup instance stop` | Each window is listed under its project's name; `instance stop` stops it and the window says so | Each window is listed under its project's name; `instance stop` stops it and the window says so | Each window is listed under its project's name; `instance stop` stops it and the window says so |
| Follow what the instance does | `hiccup events` | CLI only: the views update live | CLI only | CLI only |

## Proxy

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Start and stop the proxy | `hiccup proxy start`, `hiccup proxy stop` | Proxy pane: Start, Stop | Proxy pane: Start, Stop | Proxy pane: Start, Stop |
| Proxy state | `hiccup proxy status` | Proxy pane | Proxy pane | Proxy pane |
| Listen addresses, upstream TLS, client certificates, host overrides | `hiccup proxy start --listen …` and its other flags | M7 | M7 | M7 |

## History

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| List and filter recorded exchanges | `hiccup history list` | History pane: the filter bar (host, method, status, MIME, search, In scope); new exchanges appear live | History pane: the filter bar (host, method, status, MIME, search, In scope); new exchanges appear live | History page: the filter bar (host, method, status, MIME, search, In scope); new exchanges appear live |
| Show an exchange, byte for byte | `hiccup history show` | History pane: select a row; its request and response below, each as Raw (highlighted, with escapes for what text cannot hold), Headers or Hex | History pane: select a row; its request and response below, each as Raw (highlighted, with escapes), Headers or Hex | History page: select a row; its request and response below, each as Raw (highlighted, with escapes), Headers or Hex |
| Copy a request as a curl command | `hiccup history show ID --curl` | History pane: right-click > Copy as curl | History pane: right-click > Copy as curl | History page: right-click a row, or ⋮ > Copy as curl |
| Copy a request as received | `hiccup history show ID --request` | History pane: right-click > Copy Raw Request | History pane: right-click > Copy Raw Request | History page: right-click a row, or ⋮ > Copy Raw Request |
| Send an exchange to the Repeater | `hiccup repeater new --from-history ID` | History pane: right-click > Send to Repeater | History pane: right-click > Send to Repeater | History page: right-click a row, or ⋮ > Send to Repeater |
| Add an exchange's host to the scope | `hiccup scope add --host HOST` | History pane: right-click > Add Host to Scope | History pane: right-click > Add Host to Scope | History page: right-click a row, or ⋮ > Add Host to Scope |
| Export the history | `hiccup history export` | History pane: Export… in the toolbar, of what the filter shows | History pane: Export… above the list, of what the filter shows | History page: Export… in the filter bar, of what the filter shows |

## Intercept

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Hold requests or responses, with rules | `hiccup intercept on`, `hiccup intercept off`, `hiccup intercept status` | Intercept pane: Requests and Responses, with hosts, methods, path, in scope, timeout | Intercept pane: the same rules bar | Intercept page: the same rules bar |
| See held messages | `hiccup intercept list`, `hiccup intercept show` | Intercept pane: the queue, live; select one to see it | Intercept pane: the queue, live; select one to see it | Intercept page: the queue, live; select one to see it |
| Edit, forward or drop a held message | `hiccup intercept edit`, `hiccup intercept forward`, `hiccup intercept drop` | Intercept pane: the editor, then Forward (⌘↩), Drop (⌥⌘⌫) or Forward All | Intercept pane: the editor, then Forward (Ctrl+Enter), Drop (Ctrl+Alt+Backspace) or Forward All | Intercept page: the editor, then Forward (Ctrl+Enter), Drop (Ctrl+Alt+Backspace) or Forward All |
| Keep Content-Length right while editing | `hiccup intercept edit ID --update-content-length` | Intercept pane: Update Content-Length, applied as you type | Intercept pane: Update Content-Length, applied as you type | Intercept page: Update Content-Length, applied as you type |

## Repeater

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Tabs: create, list, show, rename, close | `hiccup repeater new`, `hiccup repeater list`, `hiccup repeater show`, `hiccup repeater rename`, `hiccup repeater close` | M6 | M6 | M6 |
| Edit a tab's request and target | `hiccup repeater edit` | M6 | M6 | M6 |
| Send, and browse past sends | `hiccup repeater send`, `hiccup repeater history` | M6 | M6 | M6 |
| Send one request without an instance | `hiccup send` | CLI only: a Repeater tab (M6) | CLI only | CLI only |

## Scope

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Edit the scope rules | `hiccup scope add`, `hiccup scope remove`, `hiccup scope list` | M7 | M7 | M7 |
| Check whether a URL is in scope | `hiccup scope test` | M7 | M7 | M7 |

## Certificate authority and settings

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| CA details and export, with install guidance | `hiccup ca info`, `hiccup ca export` | M7 | M7 | M7 |
| Regenerate the CA | `hiccup ca regenerate` | M7 | M7 | M7 |
| Saved defaults | `hiccup config get`, `hiccup config set`, `hiccup config unset` | M7 | M7 | M7 |

## The CLI itself

| Feature | CLI | macOS | Windows | Linux |
|---------|-----|-------|---------|-------|
| Shell completions | `hiccup completions` | CLI only | CLI only | CLI only |
| Man pages | `hiccup man` | CLI only | CLI only | CLI only |
