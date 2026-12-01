// SPDX-License-Identifier: AGPL-3.0-or-later

import AppKit
import Foundation
import Hiccup

extension HistorySummary: Identifiable {}

/// The project's recorded exchanges, newest first, loaded a page at a time,
/// and kept up to date as the proxy records more.
@MainActor
final class HistoryModel: ObservableObject {
    /// The filter bar: empty fields match everything.
    struct Filter: Equatable {
        var host = ""
        var method = ""
        var status = ""
        var mime = ""
        var search = ""
        var inScope = false
    }

    @Published var filter = Filter()
    @Published private(set) var items: [HistorySummary] = []
    /// What the last action did, or why it failed.
    @Published private(set) var notice: String?
    /// The exchange selected in the list, with its messages.
    @Published private(set) var selected: HistoryItem?

    private let hiccup: Hiccup
    private var loadingOlder = false
    /// No older exchange matches the filter.
    private var complete = false
    private var refreshing = false
    private var refreshAgain = false
    private static let pageSize: UInt32 = 500

    init(hiccup: Hiccup) {
        self.hiccup = hiccup
    }

    /// Lists again from the newest, e.g. after the filter changed.
    func reload() async {
        items = []
        complete = false
        notice = nil
        await loadOlder()
    }

    /// The next page, once the list is scrolled to its end.
    func loadOlder() async {
        guard !loadingOlder, !complete else { return }
        loadingOlder = true
        defer { loadingOlder = false }
        do {
            let page = try await hiccup.historyList(params: params(before: items.last?.id))
            items += page.items
            complete = page.items.count < Self.pageSize
        } catch {
            notice = describe(error)
        }
    }

    /// Adds what was recorded since the newest shown (`history.recorded`).
    /// Calls that arrive while one runs are folded into one more.
    func refresh() async {
        guard !refreshing else {
            refreshAgain = true
            return
        }
        refreshing = true
        defer { refreshing = false }
        repeat {
            refreshAgain = false
            guard let newest = items.first?.id else {
                // Empty so far: the first load found nothing, so it is no
                // longer complete.
                complete = false
                await loadOlder()
                continue
            }
            var newer: [HistorySummary] = []
            var before: UInt64?
            do {
                // Newest first: page down to the newest shown.
                while true {
                    let page = try await hiccup.historyList(
                        params: params(before: before, after: newest))
                    newer += page.items
                    guard page.items.count == Self.pageSize, let last = page.items.last else { break }
                    before = last.id
                }
            } catch {
                notice = describe(error)
                return
            }
            items.insert(contentsOf: newer, at: 0)
        } while refreshAgain
    }

    /// Shows the exchange `id` below the list, or none.
    func select(_ id: UInt64?) async {
        guard let id else {
            selected = nil
            return
        }
        guard selected?.summary.id != id else { return }
        do {
            let item = try await hiccup.historyShow(id: id)
            selected = item
        } catch {
            notice = describe(error)
        }
    }

    func sendToRepeater(_ id: UInt64) async {
        await act {
            let tab = try await self.hiccup.repeaterNew(params: RepeaterNewParams(fromHistory: id))
            return "Sent to Repeater as tab \(tab.id), \(tab.name)."
        }
    }

    func copyRequest(_ id: UInt64) async {
        await act {
            let item = try await self.hiccup.historyShow(id: id)
            Self.copy(String(decoding: item.received, as: UTF8.self))
            return "Copied request \(id) as text, as the proxy received it."
        }
    }

    func copyAsCurl(_ id: UInt64) async {
        await act {
            let item = try await self.hiccup.historyShow(id: id)
            let s = item.summary
            Self.copy(try curlCommand(request: item.forwarded, tls: s.tls, upstream: s.upstream))
            return "Copied the request as a curl command."
        }
    }

    func addHostToScope(_ id: UInt64) async {
        guard let summary = items.first(where: { $0.id == id }) else { return }
        let host = Self.host(summary)
        let rule = ScopeRuleParams(host: host)
        await act {
            if try await self.hiccup.scopeList().rules.contains(rule) {
                return "\(host) is already in the scope."
            }
            _ = try await self.hiccup.scopeAdd(params: rule)
            return "Added \(host) to the scope: \"In scope\" now shows its exchanges."
        }
        if filter.inScope {
            let notice = self.notice
            await reload()
            self.notice = notice
        }
    }

    /// Writes what the filter matches, as `hiccup history export` does.
    func export(to url: URL) async {
        await act {
            let count = try await self.hiccup.historyExport(
                params: self.params(before: nil), path: url.path)
            return "Exported \(count) exchanges to \(url.lastPathComponent)."
        }
    }

    /// A request target without its scheme and host: an absolute-form
    /// target (`http://host/a?b`, plain HTTP through a proxy) as the server
    /// got it (`/a?b`). The Host column has the host.
    static func path(_ target: String) -> String {
        guard let scheme = target.range(of: "://") else { return target }
        let rest = target[scheme.upperBound...]
        guard let slash = rest.firstIndex(of: "/") else { return "/" }
        return String(rest[slash...])
    }

    /// The upstream host, without its port.
    static func host(_ s: HistorySummary) -> String { host(s.upstream) }

    /// A `host:port`'s host.
    static func host(_ upstream: String) -> String {
        guard let colon = upstream.lastIndex(of: ":") else { return upstream }
        return String(upstream[..<colon])
    }

    private func params(before: UInt64?, after: UInt64? = nil) -> HistoryListParams {
        let text = { (s: String) -> String? in
            let t = s.trimmingCharacters(in: .whitespaces)
            return t.isEmpty ? nil : t
        }
        return HistoryListParams(
            host: text(filter.host),
            method: text(filter.method)?.uppercased(),
            status: text(filter.status).flatMap { UInt16($0) },
            mime: text(filter.mime),
            search: text(filter.search),
            inScope: filter.inScope,
            before: before,
            after: after,
            limit: Self.pageSize
        )
    }

    private func act(_ action: @escaping () async throws -> String) async {
        do {
            notice = try await action()
        } catch {
            notice = describe(error)
        }
    }

    private static func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    private func describe(_ error: Error) -> String {
        if case HiccupError.Failed(_, let message) = error {
            return message
        }
        return "\(error)"
    }
}
