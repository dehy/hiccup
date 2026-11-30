// SPDX-License-Identifier: AGPL-3.0-or-later

import Foundation
import Hiccup

/// One open project: its instance, served to the CLI, and what the window
/// shows of it. Events from the core are moved to the main actor.
@MainActor
final class ProjectModel: ObservableObject {
    let url: URL
    /// The name the CLI selects it by: `hiccup --instance NAME …`.
    let name: String
    @Published private(set) var proxy: ProxyStatus?
    @Published private(set) var error: String?
    /// Why the CLI cannot drive this window, if it cannot.
    @Published private(set) var unserved: String?
    /// The CLI stopped the instance (`hiccup instance stop`).
    @Published private(set) var stopped = false
    /// The recorded exchanges, once the project is open.
    @Published private(set) var history: HistoryModel?
    /// The intercept queue, once the project is open.
    @Published private(set) var intercept: InterceptModel?

    private var hiccup: Hiccup?
    private var subscription: Subscription?

    init(url: URL) {
        self.url = url
        name = Self.instanceName(for: url)
    }

    /// A registry name from the file name: letters, digits, `-` and `_`, at
    /// most 32 characters.
    static func instanceName(for url: URL) -> String {
        let stem = url.deletingPathExtension().lastPathComponent.lowercased()
        let allowed = Set("abcdefghijklmnopqrstuvwxyz0123456789-_")
        let name = String(stem.map { allowed.contains($0) ? $0 : "-" }.prefix(32))
        return name.isEmpty ? "app" : name
    }

    func open() async {
        guard hiccup == nil else { return }
        do {
            let dataDir = defaultDataDir() ?? FileManager.default.temporaryDirectory.path
            let hiccup = try Hiccup(name: name, dataDir: dataDir, project: url.path)
            self.hiccup = hiccup
            history = HistoryModel(hiccup: hiccup)
            intercept = InterceptModel(hiccup: hiccup)
            subscription = hiccup.subscribe(listener: Listener { [weak self] event in
                Task { @MainActor in self?.handle(event) }
            })
            proxy = try await hiccup.proxyStatus()
            // The window works without the CLI: a registry failure is a warning.
            let runtimeDir = ProcessInfo.processInfo.environment["HICCUP_RUNTIME_DIR"]
            do {
                try await hiccup.serve(runtimeDir: runtimeDir)
            } catch {
                unserved = describe(error)
            }
            Task { [weak self] in
                try? await hiccup.stopped()
                await self?.close()
                self?.stopped = true
            }
        } catch {
            self.error = describe(error)
        }
    }

    func toggleProxy() async {
        guard let hiccup else { return }
        error = nil
        do {
            if proxy?.running == true {
                proxy = try await hiccup.proxyStop()
            } else {
                proxy = try await hiccup.proxyStart(
                    params: ProxyStartParams(listen: ["127.0.0.1:8080"])
                ).proxy
            }
        } catch {
            self.error = describe(error)
        }
    }

    /// Stops the proxy and the control server, and writes the history.
    func close() async {
        subscription?.cancel()
        subscription = nil
        if let hiccup {
            self.hiccup = nil
            try? await hiccup.close()
        }
    }

    private func handle(_ event: Event) {
        switch event {
        case .proxyState(let status):
            proxy = status
        case .historyRecorded:
            Task { await history?.refresh() }
        case .interceptPending, .interceptResolved:
            Task { await intercept?.refresh() }
        case .lagged:
            Task {
                await history?.refresh()
                await intercept?.refresh()
            }
        default:
            break
        }
    }

    private func describe(_ error: Error) -> String {
        if case HiccupError.Failed(_, let message) = error {
            return message
        }
        return "\(error)"
    }
}

/// Hands the core's events to a closure.
final class Listener: EventListener {
    private let handler: @Sendable (Event) -> Void

    init(_ handler: @escaping @Sendable (Event) -> Void) {
        self.handler = handler
    }

    func onEvent(event: Event) {
        handler(event)
    }
}
