// SPDX-License-Identifier: AGPL-3.0-or-later

import Hiccup
import SwiftUI

/// Hold, edit, forward and drop messages: the rules bar, the queue, and the
/// selected message in the editor.
struct InterceptPane: View {
    @ObservedObject var intercept: InterceptModel
    @State private var selection: UInt64?

    var body: some View {
        VSplitView {
            VStack(spacing: 0) {
                RulesBar(intercept: intercept).padding(8)
                Divider()
                queue
            }
            .frame(minHeight: 140)
            editor.frame(minHeight: 200)
        }
        .onChange(of: selection) { id in Task { await intercept.select(id) } }
        .onChange(of: intercept.items.map(\.id)) { ids in
            // Resolved elsewhere (the CLI, a timeout): select the next one.
            if let id = selection, !ids.contains(id) { selection = ids.first }
            if selection == nil { selection = ids.first }
        }
        .task {
            await intercept.load()
            // Held before the pane opened: the IDs did not change, so select here.
            if selection == nil { selection = intercept.items.first?.id }
        }
    }

    private var queue: some View {
        // Each item's waiting time, counted from when the queue was listed.
        TimelineView(.periodic(from: .now, by: 1)) { context in
            Table(intercept.items, selection: $selection) {
                TableColumn("#") { s in Text(String(s.id)).monospacedDigit() }.width(min: 30, ideal: 40, max: 60)
                TableColumn("Direction", value: \.direction).width(min: 60, ideal: 75, max: 90)
                TableColumn("Method", value: \.method).width(min: 50, ideal: 70, max: 100)
                TableColumn("Host") { s in Text(HistoryModel.host(s.upstream)) }.width(min: 80, ideal: 160)
                TableColumn("Target") { s in Text(HistoryModel.path(s.target)) }.width(min: 120, ideal: 280)
                TableColumn("Status") { s in Text(s.status.map(String.init) ?? "").monospacedDigit() }
                    .width(min: 40, ideal: 50, max: 70)
                TableColumn("Waiting") { s in
                    let held = Double(s.ageMs) / 1000 + context.date.timeIntervalSince(intercept.listedAt)
                    Text("\(Int(held)) s").monospacedDigit()
                }
                .width(min: 50, ideal: 60, max: 80)
            }
        }
    }

    /// The editor's fix, when Update Content-Length is on.
    private var fixContentLength: (@MainActor (Data) -> Data)? {
        guard intercept.fixContentLength else { return nil }
        let intercept = intercept
        return { raw in intercept.fixed(raw) }
    }

    @ViewBuilder private var editor: some View {
        if let item = intercept.selected {
            VStack(spacing: 0) {
                MessageView(
                    title: "Held \(item.summary.direction) \(item.summary.id): edit, then forward or drop",
                    kind: item.summary.direction == "response" ? .response : .request,
                    raw: $intercept.edited,
                    editable: true,
                    fix: fixContentLength)
                Divider()
                HStack {
                    notice
                    Spacer()
                    Toggle("Update Content-Length", isOn: $intercept.fixContentLength)
                        .toggleStyle(.checkbox)
                        .help("Keep Content-Length to the body's length as you edit; no other byte changes")
                    Button("Drop", role: .destructive) { Task { await intercept.drop() } }
                        // Not ⌘⌫: in the editor, it deletes to the start of the line.
                        .keyboardShortcut(.delete, modifiers: [.command, .option])
                        .help("The client gets a 502 response from Hiccup (⌥⌘⌫)")
                    Button("Forward") { Task { await intercept.forward() } }
                        .keyboardShortcut(.return, modifiers: .command)
                        .buttonStyle(.borderedProminent)
                        .help("Send it on, with your edits, byte for byte (⌘↩)")
                }
                .padding(8)
            }
        } else {
            VStack(spacing: 8) {
                Text(intercept.rules.requests || intercept.rules.responses
                     ? "Nothing held. Matching messages wait here until you forward or drop them."
                     : "Turn on Requests or Responses to hold matching messages here.")
                    .foregroundStyle(.secondary)
                notice
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder private var notice: some View {
        if let notice = intercept.notice {
            Label(notice, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
        }
    }
}

/// What to hold: the directions, their rules, and the timeout. Toggles
/// apply at once, fields on Return.
private struct RulesBar: View {
    @ObservedObject var intercept: InterceptModel

    var body: some View {
        HStack {
            Toggle("Requests", isOn: applying(\.requests)).fixedSize()
            Toggle("Responses", isOn: applying(\.responses)).fixedSize()
            Divider().frame(height: 18)
            TextField("Hosts", text: $intercept.rules.hosts)
                .frame(minWidth: 60, idealWidth: 160, maxWidth: 220)
                .help("Host patterns, comma-separated: example.com, *.example.com")
            TextField("Methods", text: $intercept.rules.methods)
                .frame(minWidth: 50, idealWidth: 90, maxWidth: 120)
                .help("Methods, comma-separated: POST, PUT")
            TextField("Path", text: $intercept.rules.path)
                .frame(minWidth: 50, maxWidth: .infinity)
                .help("A regular expression matched against the path and query")
            Toggle("In scope", isOn: applying(\.inScope)).fixedSize()
            TextField("Timeout", text: $intercept.rules.timeout)
                .frame(minWidth: 40, idealWidth: 60, maxWidth: 70)
                .help("Seconds a message may wait; empty: forever")
            Picker("then", selection: applying(\.dropOnTimeout)) {
                Text("forward").tag(false)
                Text("drop").tag(true)
            }
            .fixedSize()
            Spacer()
            Button("Forward All") { Task { await intercept.forwardAll() } }
                .disabled(intercept.items.isEmpty)
                .fixedSize()
        }
        .textFieldStyle(.roundedBorder)
        .toggleStyle(.checkbox)
        .onSubmit { Task { await intercept.apply() } }
    }

    /// A control that applies the rules when the user changes it; not when
    /// the core's settings are shown (that would write them back).
    private func applying<T>(_ key: WritableKeyPath<InterceptModel.Rules, T>) -> Binding<T> {
        Binding(
            get: { intercept.rules[keyPath: key] },
            set: { value in
                intercept.rules[keyPath: key] = value
                Task { await intercept.apply() }
            })
    }
}
