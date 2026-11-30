// SPDX-License-Identifier: AGPL-3.0-or-later

//! One HTTP message: Raw (highlighted, or editable), Headers and Hex. The
//! text comes from the core (ADR 0009), so editing keeps the exact bytes.
//! The intercept page and Repeater reuse it, editable.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use hiccup_control::api::MessageKind;
use hiccup_ffi::{Newline, SpanKind, TextSpan};

/// Called with the bytes after each edit.
type Edited = Box<dyn Fn(Vec<u8>)>;

/// A message view: its widget, and what it shows.
pub struct MessageView {
    widget: gtk::Box,
    title: gtk::Label,
    stack: gtk::Stack,
    raw: gtk::TextView,
    headers: gtk::ListBox,
    hex: gtk::TextView,
    /// The body's line ending when the message was shown: kept while it is
    /// edited (ADR 0009).
    body_newline: Cell<Newline>,
    /// Set while the text is replaced, so that it is not taken as an edit.
    showing: Cell<bool>,
    /// The bytes after each edit, when editable.
    edited: RefCell<Option<Edited>>,
}

impl MessageView {
    /// An empty view titled `title`.
    pub fn new(title: &str) -> Rc<Self> {
        let mono = |editable| {
            gtk::TextView::builder()
                .monospace(true)
                .editable(editable)
                .wrap_mode(gtk::WrapMode::WordChar)
                .left_margin(6)
                .right_margin(6)
                .top_margin(6)
                .bottom_margin(6)
                .build()
        };
        let raw = mono(false);
        let hex = mono(false);
        hex.set_wrap_mode(gtk::WrapMode::None);
        add_tags(&raw.buffer());
        let headers = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let stack = gtk::Stack::new();
        let scrolled = |child: &gtk::Widget| {
            gtk::ScrolledWindow::builder()
                .child(child)
                .vexpand(true)
                .hexpand(true)
                .build()
        };
        stack.add_titled(&scrolled(raw.upcast_ref()), Some("raw"), "Raw");
        stack.add_titled(&scrolled(headers.upcast_ref()), Some("headers"), "Headers");
        stack.add_titled(&scrolled(hex.upcast_ref()), Some("hex"), "Hex");
        let none = gtk::Label::builder().label("None").build();
        none.add_css_class("dim-label");
        stack.add_named(&none, Some("none"));

        let title = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        title.add_css_class("heading");
        let switcher = gtk::StackSwitcher::builder().stack(&stack).build();
        let bar = gtk::Box::builder()
            .spacing(6)
            .margin_start(6)
            .margin_end(6)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        bar.append(&title);
        bar.append(&switcher);
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.append(&bar);
        widget.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        widget.append(&stack);

        let view = Rc::new(Self {
            widget,
            title,
            stack,
            raw,
            headers,
            hex,
            body_newline: Cell::new(Newline::Crlf),
            showing: Cell::new(false),
            edited: RefCell::default(),
        });
        let weak = Rc::downgrade(&view);
        view.raw.buffer().connect_changed(move |buffer| {
            let Some(view) = weak.upgrade() else { return };
            if view.showing.get() || !view.raw.is_editable() {
                return;
            }
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let bytes = hiccup_ffi::message_bytes(text.into(), view.body_newline.get());
            if let Some(edited) = view.edited.borrow().as_ref() {
                edited(bytes);
            }
        });
        view
    }

    /// The view's widget.
    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    pub fn set_title(&self, title: &str) {
        self.title.set_label(title);
    }

    /// Calls `edited` with the bytes after each edit.
    #[allow(
        dead_code,
        reason = "the intercept page and Repeater (M5, M6) edit through it"
    )]
    pub fn set_edited(&self, edited: impl Fn(Vec<u8>) + 'static) {
        *self.edited.borrow_mut() = Some(Box::new(edited));
    }

    /// Shows `raw`, or "None" when there is no message (no response yet).
    pub fn show(&self, raw: Option<Vec<u8>>, kind: MessageKind, editable: bool) {
        let Some(raw) = raw else {
            self.stack.set_visible_child_name("none");
            return;
        };
        if self.stack.visible_child_name().as_deref() == Some("none") {
            self.stack.set_visible_child_name("raw");
        }
        let message = hiccup_ffi::message_text(raw.clone(), kind);
        self.body_newline.set(message.body_newline);
        let buffer = self.raw.buffer();
        self.showing.set(true);
        buffer.set_text(&message.text);
        let chars = char_offsets(&message.text);
        for span in &message.spans {
            if let Some(tag) = tag(span) {
                let (start, end) = (chars(span.start), chars(span.end));
                buffer.apply_tag_by_name(
                    tag,
                    &buffer.iter_at_offset(start),
                    &buffer.iter_at_offset(end),
                );
            }
        }
        self.showing.set(false);
        self.raw.set_editable(editable);

        while let Some(row) = self.headers.first_child() {
            self.headers.remove(&row);
        }
        for header in message.headers {
            let row = gtk::Box::builder()
                .spacing(12)
                .margin_start(6)
                .margin_end(6)
                .margin_top(2)
                .margin_bottom(2)
                .build();
            let name = gtk::Label::builder()
                .label(&header.name)
                .xalign(0.0)
                .selectable(true)
                .build();
            name.add_css_class("heading");
            let value = gtk::Label::builder()
                .label(&header.value)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .selectable(true)
                .hexpand(true)
                .build();
            row.append(&name);
            row.append(&value);
            self.headers.append(&row);
        }
        self.hex.buffer().set_text(&hiccup_ffi::hex_dump(raw));
    }
}

/// The highlighting tags, one per span kind: the same colours as on macOS
/// and Windows.
fn add_tags(buffer: &gtk::TextBuffer) {
    let table = buffer.tag_table();
    let tag = |name: &str| gtk::TextTag::builder().name(name).build();
    let colored = |name: &str, color: &str| {
        let t = tag(name);
        t.set_foreground(Some(color));
        t
    };
    table.add(&colored("method", "#9b4dca"));
    table.add(&colored("target", "#1f6fd1"));
    table.add(&colored("version", "#808080"));
    table.add(&colored("header-name", "#138d9c"));
    let extra = tag("extra");
    extra.set_background(Some("#ffe7c2"));
    table.add(&extra);
    let anomaly = tag("anomaly");
    anomaly.set_underline(gtk::pango::Underline::Error);
    anomaly.set_background(Some("#ffd6d6"));
    table.add(&anomaly);
    table.add(&colored("escape", "#d96c00"));
}

/// The tag for a span, if it has a style.
fn tag(span: &TextSpan) -> Option<&'static str> {
    Some(match span.kind {
        SpanKind::Method | SpanKind::Status => "method",
        SpanKind::Target => "target",
        SpanKind::Version | SpanKind::Reason => "version",
        SpanKind::HeaderName => "header-name",
        SpanKind::HeaderValue => return None,
        SpanKind::Extra => "extra",
        SpanKind::Anomaly => "anomaly",
        SpanKind::Escape => "escape",
    })
}

/// Maps the core's UTF-16 offsets into `text` to the character offsets GTK
/// counts.
fn char_offsets(text: &str) -> impl Fn(u32) -> i32 {
    // The character index at each UTF-16 offset.
    let mut chars = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.chars().enumerate() {
        for _ in 0..c.len_utf16() {
            chars.push(i);
        }
    }
    chars.push(text.chars().count());
    move |utf16| {
        let i = chars[(utf16 as usize).min(chars.len() - 1)];
        i32::try_from(i).unwrap_or(i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::char_offsets;

    #[test]
    fn utf16_offsets_become_character_offsets() {
        // "é" is one unit, "😀" two, each one character.
        let at = char_offsets("aé😀b");
        assert_eq!([at(0), at(1), at(2), at(4), at(5)], [0, 1, 2, 3, 4]);
    }
}
