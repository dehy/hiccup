// SPDX-License-Identifier: AGPL-3.0-or-later

import SwiftUI
import Hiccup

enum Pane: String, CaseIterable, Identifiable {
    case proxy, intercept, history, repeater, settings
    var id: Self { self }

    var title: String {
        switch self {
        case .proxy: "Proxy"
        case .intercept: "Intercept"
        case .history: "History"
        case .repeater: "Repeater"
        case .settings: "Settings"
        }
    }

    var icon: String {
        switch self {
        case .proxy: "arrow.left.arrow.right"
        case .intercept: "hand.raised"
        case .history: "list.bullet.rectangle"
        case .repeater: "arrow.clockwise"
        case .settings: "gearshape"
        }
    }
}

/// A project's window: the tools in a sidebar.
struct ProjectWindow: View {
    @StateObject private var model: ProjectModel
    @State private var pane: Pane? = .proxy

    init(url: URL) {
        _model = StateObject(wrappedValue: ProjectModel(url: url))
    }

    var body: some View {
        NavigationSplitView {
            List(Pane.allCases, selection: $pane) { pane in
                Label(pane.title, systemImage: pane.icon).tag(pane)
            }
            .navigationSplitViewColumnWidth(min: 160, ideal: 180)
        } detail: {
            switch pane ?? .proxy {
            case .proxy: ProxyPane(model: model)
            case .intercept:
                if let intercept = model.intercept {
                    InterceptPane(intercept: intercept)
                } else {
                    Planned(text: "Intercept shows once the project is open.")
                }
            case .history:
                if let history = model.history {
                    HistoryPane(history: history)
                } else {
                    Planned(text: "The history shows once the project is open.")
                }
            case .repeater: Planned(text: "Repeater tabs come to the app in M6. `hiccup repeater` works today.")
            case .settings: Planned(text: "Settings come to the app in M7. `hiccup config` works today.")
            }
        }
        .navigationTitle(model.url.deletingPathExtension().lastPathComponent)
        .frame(minWidth: 640, minHeight: 400)
        .task { await model.open() }
        .onDisappear { Task { await model.close() } }
    }
}

struct ProxyPane: View {
    @ObservedObject var model: ProjectModel

    var body: some View {
        Form {
            if model.stopped {
                Text("The instance was stopped from the CLI. Close this window and open the project again.")
            } else {
                LabeledContent("Proxy") {
                    if let proxy = model.proxy, proxy.running {
                        Text("Listening on \(proxy.listen.joined(separator: ", "))")
                    } else {
                        Text("Stopped")
                    }
                }
                Button(model.proxy?.running == true ? "Stop" : "Start") {
                    Task { await model.toggleProxy() }
                }
                .disabled(model.proxy == nil)
                if let unserved = model.unserved {
                    LabeledContent("From a terminal") {
                        Text("Unavailable: \(unserved)").foregroundStyle(.orange)
                    }
                } else {
                    LabeledContent("From a terminal") {
                        Text("hiccup --instance \(model.name) proxy start").textSelection(.enabled)
                            .font(.body.monospaced())
                    }
                }
            }
            if let error = model.error {
                Text(error).foregroundStyle(.red)
            }
        }
        .formStyle(.grouped)
        .padding()
    }
}

struct Planned: View {
    let text: LocalizedStringKey

    var body: some View {
        Text(text).foregroundStyle(.secondary).padding()
    }
}
