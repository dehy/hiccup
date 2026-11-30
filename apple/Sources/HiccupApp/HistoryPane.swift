// SPDX-License-Identifier: AGPL-3.0-or-later

import AppKit
import Hiccup
import SwiftUI

/// The recorded exchanges: a filter bar, the list, a context menu, and the
/// selected exchange's messages below.
struct HistoryPane: View {
    @ObservedObject var history: HistoryModel
    @State private var selection = Set<UInt64>()

    var body: some View {
        VSplitView {
            list
                .frame(minHeight: 160)
            ExchangeView(item: history.selected)
                .frame(minHeight: 160)
        }
        .onChange(of: selection) { ids in
            Task { await history.select(ids.count == 1 ? ids.first : nil) }
        }
        .toolbar {
            Button {
                export()
            } label: {
                Label("Export…", systemImage: "square.and.arrow.up")
            }
            .help("Export what the filter shows, as hiccup history export does")
        }
        .task { await history.reload() }
    }

    private var list: some View {
        VStack(spacing: 0) {
            FilterBar(history: history)
                .padding(8)
            Divider()
            Table(history.items, selection: $selection) {
                TableColumn("#") { s in
                    Text(String(s.id)).monospacedDigit()
                        // The end of the list is in view: load the next page.
                        .onAppear {
                            if s.id == history.items.last?.id {
                                Task { await history.loadOlder() }
                            }
                        }
                }
                .width(min: 40, ideal: 60, max: 90)
                TableColumn("Method", value: \.method).width(min: 50, ideal: 70, max: 110)
                TableColumn("Host") { s in Text(HistoryModel.host(s)) }
                    .width(min: 80, ideal: 180)
                TableColumn("Target") { s in Text(HistoryModel.path(s.target)) }.width(min: 120, ideal: 320)
                TableColumn("Status") { s in
                    Text(s.status.map(String.init) ?? (s.error == nil ? "" : "failed"))
                        .monospacedDigit()
                }
                .width(min: 40, ideal: 55, max: 80)
                TableColumn("MIME") { s in Text(s.mime ?? "") }.width(min: 60, ideal: 130)
                TableColumn("Size") { s in
                    Text(s.responseSize.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? "")
                        .monospacedDigit()
                }
                .width(min: 50, ideal: 70, max: 100)
                TableColumn("Time") { s in Text("\(s.durationMs) ms").monospacedDigit() }
                    .width(min: 50, ideal: 70, max: 100)
            }
            .contextMenu(forSelectionType: UInt64.self) { ids in
                if let id = ids.first, ids.count == 1 {
                    Button("Send to Repeater") { Task { await history.sendToRepeater(id) } }
                    Divider()
                    Button("Copy Raw Request") { Task { await history.copyRequest(id) } }
                    Button("Copy as curl") { Task { await history.copyAsCurl(id) } }
                    Divider()
                    Button("Add Host to Scope") { Task { await history.addHostToScope(id) } }
                }
            }
            if let notice = history.notice {
                Divider()
                Label(notice, systemImage: "info.circle")
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                    .background(.bar)
                    .textSelection(.enabled)
            }
        }
    }

    private func export() {
        let panel = NSSavePanel()
        // No content type: the panel would add its extension to ours.
        panel.nameFieldStringValue = "history.jsonl"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task { await history.export(to: url) }
    }
}

/// The selected exchange: its request and response, side by side.
private struct ExchangeView: View {
    let item: HistoryItem?

    var body: some View {
        if let item {
            HSplitView {
                MessageView(
                    // As sent to the server: origin-form, with any edits.
                    title: item.summary.requestEdited ? "Request, as sent (edited in the intercept queue)" : "Request",
                    kind: .request,
                    raw: .constant(item.forwarded))
                MessageView(
                    title: item.summary.responseEdited ? "Response, as received (edited before it was delivered)" : "Response",
                    kind: .response,
                    raw: .constant(item.response))
            }
        } else {
            Text("Select an exchange to see its request and response.")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// Host, method, status, MIME, text and scope: applied on Return.
private struct FilterBar: View {
    @ObservedObject var history: HistoryModel

    var body: some View {
        HStack {
            // Every field can shrink: the bar never makes the pane wider
            // than the window.
            TextField("Host", text: $history.filter.host)
                .frame(minWidth: 50, idealWidth: 160, maxWidth: 240)
            TextField("Method", text: $history.filter.method)
                .frame(minWidth: 40, idealWidth: 70, maxWidth: 80)
            TextField("Status", text: $history.filter.status)
                .frame(minWidth: 40, idealWidth: 60, maxWidth: 70)
            TextField("MIME", text: $history.filter.mime)
                .frame(minWidth: 40, idealWidth: 100, maxWidth: 140)
            TextField("Search", text: $history.filter.search)
                .frame(minWidth: 60, maxWidth: .infinity)
                .help("Text found in the request or the response, case-sensitive")
            Toggle("In scope", isOn: $history.filter.inScope)
                .fixedSize()
            Button("Clear") {
                history.filter = HistoryModel.Filter()
                Task { await history.reload() }
            }
            .disabled(history.filter == HistoryModel.Filter())
            .fixedSize()
        }
        .textFieldStyle(.roundedBorder)
        .onSubmit { Task { await history.reload() } }
        .onChange(of: history.filter.inScope) { _ in Task { await history.reload() } }
    }
}
