// SPDX-License-Identifier: AGPL-3.0-or-later

import AppKit
import Hiccup
import SwiftUI

/// One HTTP message: Raw (highlighted, or editable), Headers and Hex. The
/// text comes from the core (ADR 0009), so editing keeps the exact bytes.
/// The intercept pane and Repeater reuse it, editable.
struct MessageView: View {
    enum Mode: String, CaseIterable, Identifiable {
        case raw = "Raw"
        case headers = "Headers"
        case hex = "Hex"
        var id: Self { self }
    }

    let title: String
    let kind: MessageKind
    /// The message, or nil when there is none (no response yet).
    @Binding var raw: Data?
    var editable = false
    /// Applied to the bytes after each edit, e.g. to update Content-Length;
    /// the text shows its result.
    var fix: (@MainActor (Data) -> Data)?
    @State private var mode = Mode.raw

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(title).font(.headline)
                Spacer()
                Picker("View", selection: $mode) {
                    ForEach(Mode.allCases) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            .padding(6)
            Divider()
            if let data = raw {
                switch mode {
                case .raw:
                    RawText(raw: data, kind: kind, editable: editable, edited: { raw = $0 }, fix: fix)
                case .headers:
                    HeadersTable(headers: messageText(raw: data, kind: kind).headers)
                case .hex:
                    RawText.plain(hexDump(raw: data))
                }
            } else {
                Text("None").foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}

private struct HeadersTable: View {
    struct Row: Identifiable {
        let id: Int
        let header: HeaderText
    }

    let headers: [HeaderText]

    var body: some View {
        Table(headers.enumerated().map { Row(id: $0.offset, header: $0.element) }) {
            TableColumn("Name") { Text($0.header.name).textSelection(.enabled) }
                .width(min: 80, ideal: 160)
            TableColumn("Value") { Text($0.header.value).textSelection(.enabled) }
        }
    }
}

/// The text of a message in an `NSTextView`, highlighted from the core's
/// spans (UTF-16 ranges: what `NSRange` counts).
struct RawText: NSViewRepresentable {
    let raw: Data
    let kind: MessageKind?
    let editable: Bool
    /// The bytes after each edit.
    var edited: ((Data) -> Void)?
    /// Applied to the bytes after each edit.
    var fix: (@MainActor (Data) -> Data)?

    /// Monospaced text, without highlighting (the hex view).
    static func plain(_ text: String) -> RawText {
        RawText(raw: Data(text.utf8), kind: nil, editable: false)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        let view = scroll.documentView as! NSTextView
        view.isRichText = false
        view.allowsUndo = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.smartInsertDeleteEnabled = false
        view.textContainerInset = NSSize(width: 4, height: 4)
        view.delegate = context.coordinator
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let view = scroll.documentView as! NSTextView
        context.coordinator.parent = self
        view.isEditable = editable
        // Not while typing: the text is the user's until the bytes change.
        guard raw != context.coordinator.shown else { return }
        context.coordinator.shown = raw
        let (text, newline) = attributed()
        context.coordinator.bodyNewline = newline
        view.textStorage?.setAttributedString(text)
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: RawText
        var shown: Data?
        /// The body's line ending when the message was shown: kept while
        /// it is edited (ADR 0009).
        var bodyNewline = Newline.crlf

        init(parent: RawText) { self.parent = parent }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            let typed = messageBytes(text: view.string, bodyNewline: bodyNewline)
            let bytes = parent.fix?(typed) ?? typed
            shown = bytes
            parent.edited?(bytes)
            // Highlight again (the parts may have moved). Unchanged, the text
            // reads as typed; fixed, it shows the fix, and the cursor keeps
            // its place.
            let (text, newline) = RawText(raw: bytes, kind: parent.kind, editable: true).attributed()
            guard newline == bodyNewline, bytes != typed || text.string == view.string else { return }
            let old = view.string as NSString
            let new = text.string as NSString
            var first = 0
            while first < min(old.length, new.length), old.character(at: first) == new.character(at: first) {
                first += 1
            }
            let delta = new.length - old.length
            let selection = view.selectedRanges.map { value -> NSValue in
                var range = value.rangeValue
                if range.location > first { range.location = max(first, range.location + delta) }
                return NSValue(range: range)
            }
            view.textStorage?.setAttributedString(text)
            view.selectedRanges = selection
        }
    }

    /// The highlighted text, and what a line break stands for in its body.
    private func attributed() -> (NSAttributedString, Newline) {
        let font = NSFont.monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        guard let kind else {
            let plain = NSAttributedString(string: String(decoding: raw, as: UTF8.self), attributes: [
                .font: font, .foregroundColor: NSColor.textColor,
            ])
            return (plain, .crlf)
        }
        let message = messageText(raw: raw, kind: kind)
        let text = NSMutableAttributedString(string: message.text, attributes: [
            .font: font, .foregroundColor: NSColor.textColor,
        ])
        let length = text.length
        for span in message.spans {
            let range = NSRange(location: Int(span.start), length: Int(span.end) - Int(span.start))
            guard range.location + range.length <= length else { continue }
            text.addAttributes(Self.style(span.kind), range: range)
        }
        return (text, message.bodyNewline)
    }

    private static func style(_ kind: SpanKind) -> [NSAttributedString.Key: Any] {
        switch kind {
        case .method, .status: [.foregroundColor: NSColor.systemPurple]
        case .target: [.foregroundColor: NSColor.systemBlue]
        case .version, .reason: [.foregroundColor: NSColor.secondaryLabelColor]
        case .headerName: [.foregroundColor: NSColor.systemTeal]
        case .headerValue: [:]
        case .extra: [.backgroundColor: NSColor.systemOrange.withAlphaComponent(0.2)]
        case .anomaly: [
            .underlineStyle: NSUnderlineStyle.thick.rawValue,
            .underlineColor: NSColor.systemRed,
        ]
        case .escape: [
            .foregroundColor: NSColor.systemOrange,
            .backgroundColor: NSColor.systemOrange.withAlphaComponent(0.12),
        ]
        }
    }
}
