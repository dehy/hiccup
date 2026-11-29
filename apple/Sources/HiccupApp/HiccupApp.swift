// SPDX-License-Identifier: AGPL-3.0-or-later

// The macOS app: a window per project, each one a Hiccup instance that the
// CLI can drive (ADR 0004).

import AppKit
import SwiftUI
import UniformTypeIdentifiers

@main
struct HiccupApp: App {
    var body: some Scene {
        // A window per project file; without one, the welcome window.
        WindowGroup("Hiccup", for: URL.self) { $project in
            if let project {
                ProjectWindow(url: project)
            } else {
                Welcome()
            }
        }
        .commands {
            CommandGroup(replacing: .newItem) { ProjectCommands() }
        }
    }
}

/// File > New Project…, New Temporary Project and Open Project….
struct ProjectCommands: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("New Temporary Project") { openWindow(value: ProjectPanel.temporary()) }
            .keyboardShortcut("n", modifiers: [.command, .shift])
        Button("New Project…") { ProjectPanel.choose(new: true).map { openWindow(value: $0) } }
            .keyboardShortcut("n")
        Button("Open Project…") { ProjectPanel.choose(new: false).map { openWindow(value: $0) } }
            .keyboardShortcut("o")
    }
}

/// The window shown when no project is open.
struct Welcome: View {
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 16) {
            Text("Hiccup").font(.largeTitle.bold())
            Text("An intercepting proxy and Repeater. A project file keeps the history and the repeater tabs. A temporary project is for trying something quickly, and is not kept.")
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            HStack {
                Button("Temporary Project") { show(ProjectPanel.temporary()) }
                Button("New Project…") { ProjectPanel.choose(new: true).map(show) }
                Button("Open Project…") { ProjectPanel.choose(new: false).map(show) }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(40)
        .frame(minWidth: 420)
        .task {
            // `HiccupApp path/to/project.hiccup` opens it, e.g. from a script.
            if let url = ProjectPanel.takeLaunchProject() {
                openWindow(value: url)
                dismiss()
            }
        }
    }

    private func show(_ url: URL) {
        openWindow(value: url)
        dismiss()
    }
}

enum ProjectPanel {
    static let type = UTType(filenameExtension: "hiccup") ?? .data

    @MainActor private static var launchArguments = CommandLine.arguments.dropFirst()

    /// The project file given on the command line, once.
    @MainActor
    static func takeLaunchProject() -> URL? {
        defer { launchArguments = [] }
        return launchArguments.first { $0.hasSuffix(".hiccup") }.map { URL(fileURLWithPath: $0) }
    }

    /// A new project in the per-user temporary directory, which macOS empties
    /// on its own. The random suffix keeps each one's instance name unique.
    static func temporary() -> URL {
        let id = UUID().uuidString.prefix(8).lowercased()
        return FileManager.default.temporaryDirectory.appendingPathComponent("temporary-\(id).hiccup")
    }

    /// Asks for a new project file to create, or an existing one to open.
    @MainActor
    static func choose(new: Bool) -> URL? {
        if new {
            let panel = NSSavePanel()
            panel.allowedContentTypes = [type]
            panel.nameFieldStringValue = "Untitled.hiccup"
            return panel.runModal() == .OK ? panel.url : nil
        }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [type]
        panel.allowsMultipleSelection = false
        return panel.runModal() == .OK ? panel.url : nil
    }
}
