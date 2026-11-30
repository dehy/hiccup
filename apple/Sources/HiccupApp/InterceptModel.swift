// SPDX-License-Identifier: AGPL-3.0-or-later

import Foundation
import Hiccup

extension PendingSummary: Identifiable {}

/// The intercept queue: what to hold, what is held, and the message being
/// edited. Kept up to date by `intercept.pending` and `intercept.resolved`,
/// so a forward from the CLI shows here too.
@MainActor
final class InterceptModel: ObservableObject {
    /// The rules bar: one set of rules for both directions, as the CLI's
    /// `intercept on` gives them.
    struct Rules: Equatable {
        var requests = false
        var responses = false
        var hosts = ""
        var methods = ""
        var path = ""
        var inScope = false
        /// Seconds; empty: forever.
        var timeout = ""
        var dropOnTimeout = false
    }

    @Published var rules = Rules()
    @Published private(set) var items: [PendingSummary] = []
    /// When `items` was listed: an item's waiting time is counted from it.
    @Published private(set) var listedAt = Date()
    /// The held message shown, and its bytes as edited.
    @Published private(set) var selected: PendingItem?
    @Published var edited: Data?
    /// Keep Content-Length to the body's length while editing (opt-in,
    /// ADR 0003).
    @Published var fixContentLength = false {
        didSet { if fixContentLength { edited = edited.map(fixed) } }
    }
    @Published private(set) var notice: String?

    private let hiccup: Hiccup

    init(hiccup: Hiccup) {
        self.hiccup = hiccup
    }

    /// Reads the settings and the queue.
    func load() async {
        do {
            show(try await hiccup.interceptStatus().settings)
            await refresh()
        } catch {
            notice = describe(error)
        }
    }

    /// Lists the queue again (an item was held or resolved).
    func refresh() async {
        do {
            items = try await hiccup.interceptList()
            listedAt = Date()
            if let shown = selected?.summary.id, !items.contains(where: { $0.id == shown }) {
                selected = nil
                edited = nil
            }
        } catch {
            notice = describe(error)
        }
    }

    /// Sends the rules bar to the core. Turning a direction off forwards
    /// what it held.
    func apply() async {
        let list = { (s: String) in
            s.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        }
        let path = rules.path.trimmingCharacters(in: .whitespaces)
        let on = InterceptRulesParams(
            hosts: list(rules.hosts),
            methods: list(rules.methods).map { $0.uppercased() },
            path: path.isEmpty ? nil : path,
            inScope: rules.inScope)
        let settings = InterceptSettingsParams(
            requests: rules.requests ? on : nil,
            responses: rules.responses ? on : nil,
            timeoutMs: UInt64(rules.timeout.trimmingCharacters(in: .whitespaces)).map { $0 * 1000 },
            onTimeout: rules.dropOnTimeout ? "drop" : "forward")
        do {
            show(try await hiccup.interceptSet(params: settings).settings)
            notice = nil
        } catch {
            notice = describe(error)
        }
        await refresh()
    }

    func select(_ id: UInt64?) async {
        guard let id else {
            selected = nil
            edited = nil
            return
        }
        guard selected?.summary.id != id else { return }
        do {
            let item = try await hiccup.interceptShow(id: id)
            selected = item
            edited = item.raw
        } catch {
            notice = describe(error)
        }
    }

    /// `raw` with its Content-Length right, if asked.
    func fixed(_ raw: Data) -> Data {
        guard fixContentLength, let item = selected else { return raw }
        return updateContentLength(raw: raw, kind: item.summary.direction == "response" ? .response : .request)
    }

    /// Forwards the message shown: as edited, if it was.
    func forward() async {
        guard let item = selected else { return }
        let raw = edited.flatMap { $0 == item.raw ? nil : $0 }
        await act { try await self.hiccup.interceptForward(params: ForwardParams(id: item.summary.id, raw: raw)) }
    }

    func drop() async {
        guard let item = selected else { return }
        await act { try await self.hiccup.interceptDrop(id: item.summary.id) }
    }

    func forwardAll() async {
        await act { _ = try await self.hiccup.interceptForwardAll() }
    }

    /// The rules bar from the core's settings. Both directions share one
    /// set of rules here; the requests' win when the CLI set them apart.
    private func show(_ settings: InterceptSettingsParams) {
        let on = settings.requests ?? settings.responses
        rules = Rules(
            requests: settings.requests != nil,
            responses: settings.responses != nil,
            hosts: on?.hosts.joined(separator: ", ") ?? "",
            methods: on?.methods.joined(separator: ", ") ?? "",
            path: on?.path ?? "",
            inScope: on?.inScope ?? false,
            timeout: settings.timeoutMs.map { String($0 / 1000) } ?? "",
            dropOnTimeout: settings.onTimeout == "drop")
    }

    private func act(_ action: @escaping () async throws -> Void) async {
        do {
            try await action()
            notice = nil
        } catch {
            notice = describe(error)
        }
        await refresh()
    }

    private func describe(_ error: Error) -> String {
        if case HiccupError.Failed(_, let message) = error {
            return message
        }
        return "\(error)"
    }
}
