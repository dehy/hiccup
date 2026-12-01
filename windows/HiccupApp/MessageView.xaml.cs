// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using uniffi.hiccup_control;
using uniffi.hiccup_ffi;
using Windows.UI;

namespace HiccupApp;

/// A header in the Headers view.
public sealed record MessageHeader(string Name, string Value);

/// One HTTP message: Raw (highlighted, or editable), Headers and Hex. The
/// text comes from the core (ADR 0009), so editing keeps the exact bytes.
/// The intercept pane and Repeater reuse it, editable.
public sealed partial class MessageView : UserControl
{
    private MessageKind kind;
    private bool editable;
    private bool showing;
    /// The body's line ending when the message was shown: kept while it is
    /// edited (ADR 0009).
    private Newline bodyNewline = Newline.Crlf;

    public MessageView()
    {
        InitializeComponent();
    }

    /// The bytes after each edit.
    public event Action<byte[]>? Changed;

    /// Applied to the bytes after each edit, e.g. to update Content-Length;
    /// the text shows its result.
    public Func<byte[], byte[]>? Fix { get; set; }

    public string Title
    {
        get => TitleText.Text;
        set => TitleText.Text = value;
    }

    /// Shows `raw`, or "None" when there is no message (no response yet).
    public void Show(byte[]? raw, MessageKind kind, bool editable = false)
    {
        this.kind = kind;
        this.editable = editable;
        None.Visibility = raw is null ? Visibility.Visible : Visibility.Collapsed;
        Raw.Visibility = Headers.Visibility = Hex.Visibility = Visibility.Collapsed;
        if (raw is null) return;
        var message = HiccupFfiMethods.MessageText(raw, kind);
        bodyNewline = message.BodyNewline;
        Render(message);
        Headers.ItemsSource = message.Headers.Select(h => new MessageHeader(h.Name, h.Value)).ToList();
        Hex.Text = HiccupFfiMethods.HexDump(raw);
        ShowSelected();
    }

    /// The text, highlighted.
    private void Render(MessageText message)
    {
        showing = true;
        Raw.IsReadOnly = false;
        Raw.Document.SetText(TextSetOptions.None, message.Text);
        // RichEdit keeps the formats of the text it replaced: start plain.
        var all = Raw.Document.GetRange(0, message.Text.Length);
        all.CharacterFormat.ForegroundColor = ((SolidColorBrush)Application.Current.Resources["TextFillColorPrimaryBrush"]).Color;
        all.CharacterFormat.BackgroundColor = Colors.Transparent;
        all.CharacterFormat.Underline = UnderlineType.None;
        foreach (var span in message.Spans) Highlight(Raw.Document.GetRange((int)span.Start, (int)span.End), span.Kind);
        Raw.IsReadOnly = !editable;
        showing = false;
    }

    private void ShowView(SelectorBar sender, SelectorBarSelectionChangedEventArgs args) => ShowSelected();

    private void ShowSelected()
    {
        if (None.Visibility == Visibility.Visible) return;
        var view = (string?)Views.SelectedItem?.Tag ?? "raw";
        Raw.Visibility = view == "raw" ? Visibility.Visible : Visibility.Collapsed;
        Headers.Visibility = view == "headers" ? Visibility.Visible : Visibility.Collapsed;
        Hex.Visibility = view == "hex" ? Visibility.Visible : Visibility.Collapsed;
    }

    private void Edited(object sender, RoutedEventArgs e)
    {
        if (showing || !editable) return;
        Raw.Document.GetText(TextGetOptions.None, out var text);
        // RichEdit ends every document with a paragraph mark of its own.
        if (text.EndsWith('\r')) text = text[..^1];
        var typed = HiccupFfiMethods.MessageBytes(text, bodyNewline);
        var bytes = Fix?.Invoke(typed) ?? typed;
        Changed?.Invoke(bytes);
        if (bytes.AsSpan().SequenceEqual(typed)) return;
        // Fixed: show the fix (unless the body's line ending would read
        // differently), the cursor kept in its place.
        var message = HiccupFfiMethods.MessageText(bytes, kind);
        if (message.BodyNewline != bodyNewline) return;
        var caret = Raw.Document.Selection.StartPosition;
        Render(message);
        Raw.Document.GetText(TextGetOptions.None, out var now);
        if (now.EndsWith('\r')) now = now[..^1];
        var first = 0;
        while (first < Math.Min(text.Length, now.Length) && text[first] == now[first]) first++;
        if (caret > first) caret = Math.Max(first, caret + now.Length - text.Length);
        Raw.Document.Selection.SetRange(caret, caret);
        Headers.ItemsSource = message.Headers.Select(h => new MessageHeader(h.Name, h.Value)).ToList();
        Hex.Text = HiccupFfiMethods.HexDump(bytes);
    }

    private static void Highlight(ITextRange range, SpanKind kind)
    {
        var format = range.CharacterFormat;
        switch (kind)
        {
            case SpanKind.Method or SpanKind.Status:
                format.ForegroundColor = Color.FromArgb(255, 0x9b, 0x4d, 0xca);
                break;
            case SpanKind.Target:
                format.ForegroundColor = Color.FromArgb(255, 0x1f, 0x6f, 0xd1);
                break;
            case SpanKind.Version or SpanKind.Reason:
                format.ForegroundColor = Color.FromArgb(255, 0x80, 0x80, 0x80);
                break;
            case SpanKind.HeaderName:
                format.ForegroundColor = Color.FromArgb(255, 0x13, 0x8d, 0x9c);
                break;
            case SpanKind.Extra:
                format.BackgroundColor = Color.FromArgb(255, 0xff, 0xe7, 0xc2);
                break;
            case SpanKind.Anomaly:
                format.Underline = UnderlineType.Thick;
                format.BackgroundColor = Color.FromArgb(255, 0xff, 0xd6, 0xd6);
                break;
            case SpanKind.Escape:
                format.ForegroundColor = Color.FromArgb(255, 0xd9, 0x6c, 0x00);
                break;
        }
    }
}
