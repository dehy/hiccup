// SPDX-License-Identifier: AGPL-3.0-or-later

//! A message as editable text, and back, byte for byte (ADR 0009).
//!
//! Text widgets rewrite line endings and cannot hold invalid UTF-8, so the
//! apps show a message through this codec:
//!
//! - in the head (up to the first empty line), CRLF is a newline;
//! - in the body, a newline is the body's own line ending, [`Newline`]:
//!   the more common of CRLF and LF in it, or, if it has neither, CRLF for
//!   `multipart/*` and LF otherwise;
//! - a newline typed back, in any form (LF, CR, CRLF), is that ending;
//! - the other ending stays visible: a lone LF where a newline is CRLF is
//!   `\x0a` then a newline (`\x0a` takes the newline after it), a CRLF in
//!   an LF body is `\x0d` then a newline;
//! - printable UTF-8 and tabs are themselves;
//! - every other byte is `\xHH`: a lone CR, invalid UTF-8, control
//!   characters, and invisible characters that would hide or reorder text
//!   (zero-width, bidirectional controls);
//! - a backslash is `\\`.
//!
//! [`decode`] reverses [`message`] exactly, given the same [`Newline`].
//! Typed text is read leniently: a backslash not followed by `\` or `x` and
//! two hex digits is itself.

use hiccup_control::api::{MessageKind, MessageParseParams};

/// What a newline stands for in a message's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Newline {
    /// CRLF.
    Crlf,
    /// LF.
    Lf,
}

/// What a span of the text is, for highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// A request's method.
    Method,
    /// A request's target.
    Target,
    /// The HTTP version.
    Version,
    /// A response's status code.
    Status,
    /// A response's reason phrase.
    Reason,
    /// A header's name.
    HeaderName,
    /// A header's value.
    HeaderValue,
    /// Bytes after the message.
    Extra,
    /// Something unusual, as `message.parse` reports it.
    Anomaly,
    /// A `\xHH` or `\\` escape.
    Escape,
}

/// A span of the text, in UTF-16 code units (what Swift's `NSString` and
/// C#'s `string` count).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Its first unit.
    pub start: u32,
    /// One past its last unit.
    pub end: u32,
    /// What it is.
    pub kind: SpanKind,
}

/// A message as text, with its parts located in that text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageText {
    /// The message as text: see the module.
    pub text: String,
    /// What a newline stands for in the body: give it back to [`decode`].
    pub body_newline: Newline,
    /// Its parts, then its anomalies, then its escapes.
    pub spans: Vec<Span>,
    /// Each header's name and value, as text.
    pub headers: Vec<(String, String)>,
}

/// A piece of a head (a header's value) as text: CRLF is a newline.
#[must_use]
pub fn encode(raw: &[u8]) -> String {
    Encoder::run(raw, None).text
}

/// The bytes `text` stands for: see the module. `body_newline` is the one
/// [`message`] gave with the text.
#[must_use]
pub fn decode(text: &str, body_newline: Newline) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut in_body = false;
    let mut chars = text.chars().peekable();
    // What a newline is where we are.
    let newline = |in_body: bool| match (in_body, body_newline) {
        (true, Newline::Lf) => &b"\n"[..],
        _ => b"\r\n",
    };
    while let Some(c) = chars.next() {
        let crlf_here = newline(in_body) == b"\r\n";
        match c {
            '\r' | '\n' => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                out.extend_from_slice(newline(in_body));
            }
            '\\' => {
                if chars.next_if_eq(&'\\').is_some() {
                    out.push(b'\\');
                    continue;
                }
                let mut ahead = chars.clone();
                let byte = (ahead.next() == Some('x'))
                    .then(|| Some((ahead.next()?.to_digit(16)?, ahead.next()?.to_digit(16)?)))
                    .flatten();
                match byte {
                    Some((high, low)) => {
                        let byte = u8::try_from(high * 16 + low).expect("two hex digits");
                        out.push(byte);
                        chars = ahead;
                        // Where a newline is CRLF, the line break that shows
                        // a lone LF is not a byte.
                        if byte == b'\n' && crlf_here {
                            if chars.next_if_eq(&'\r').is_some() {
                                chars.next_if_eq(&'\n');
                            } else {
                                chars.next_if_eq(&'\n');
                            }
                        }
                    }
                    None => out.push(b'\\'),
                }
            }
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
        in_body = in_body || head_ended(&out);
    }
    out
}

/// Whether `bytes` end with an empty line: the end of a head, with LF or
/// CRLF line endings. [`body_start`] uses the same rule.
fn head_ended(bytes: &[u8]) -> bool {
    bytes.ends_with(b"\n\n") || bytes.ends_with(b"\n\r\n")
}

/// Where the body starts: after the first empty line, if there is one.
fn body_start(raw: &[u8]) -> Option<usize> {
    (1..=raw.len()).find(|&end| head_ended(&raw[..end]))
}

/// The body's line ending: the more common of CRLF and lone LF in it, or,
/// if neither is, CRLF for `multipart/*` and LF otherwise.
fn body_newline(raw: &[u8], start: usize) -> Newline {
    let body = &raw[start..];
    let lf = body.iter().filter(|&&b| b == b'\n').count();
    let crlf = body.windows(2).filter(|w| w == b"\r\n").count();
    match (crlf * 2).cmp(&lf) {
        std::cmp::Ordering::Greater => Newline::Crlf,
        std::cmp::Ordering::Less => Newline::Lf,
        std::cmp::Ordering::Equal => {
            let head = String::from_utf8_lossy(&raw[..start]).to_ascii_lowercase();
            let multipart = head
                .lines()
                .any(|l| l.starts_with("content-type:") && l.contains("multipart/"));
            if multipart {
                Newline::Crlf
            } else {
                Newline::Lf
            }
        }
    }
}

/// `raw` as text, with the parts `message.parse` finds located in it. A
/// message it cannot parse (a head too large) gets only its escapes.
#[must_use]
pub fn message(raw: &[u8], kind: MessageKind) -> MessageText {
    let body = body_start(raw).map(|start| (start, body_newline(raw, start)));
    let encoded = Encoder::run(raw, body);
    let at =
        |offset: u64| encoded.offsets[usize::try_from(offset).unwrap_or(usize::MAX).min(raw.len())];
    let mut spans = Vec::new();
    let mut headers = Vec::new();
    let params = MessageParseParams {
        raw: raw.to_vec(),
        kind,
    };
    if let Ok(view) = crate::message::parse(&params) {
        let parts = match kind {
            MessageKind::Request => [SpanKind::Method, SpanKind::Target, SpanKind::Version],
            MessageKind::Response => [SpanKind::Version, SpanKind::Status, SpanKind::Reason],
        };
        let mut span = |r: &hiccup_control::api::ByteRange, kind| {
            if r.end > r.start {
                spans.push(Span {
                    start: at(r.start),
                    end: at(r.end),
                    kind,
                });
            }
        };
        for (range, kind) in view.start_line.iter().zip(parts) {
            span(range, kind);
        }
        for header in &view.headers {
            span(&header.name, SpanKind::HeaderName);
            span(&header.value, SpanKind::HeaderValue);
            let slice = |r: &hiccup_control::api::ByteRange| {
                let (start, end) = (to_usize(r.start, raw.len()), to_usize(r.end, raw.len()));
                encode(&raw[start..end.max(start)])
            };
            headers.push((slice(&header.name), slice(&header.value)));
        }
        if let Some(extra) = &view.extra {
            span(extra, SpanKind::Extra);
        }
        for anomaly in &view.anomalies {
            span(&anomaly.at, SpanKind::Anomaly);
        }
    }
    spans.extend(encoded.escapes);
    MessageText {
        text: encoded.text,
        body_newline: body.map_or(Newline::Crlf, |(_, newline)| newline),
        spans,
        headers,
    }
}

/// `raw` as a hex dump: offset, 16 bytes in hex, then the printable ASCII.
#[must_use]
pub fn hex_dump(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len() * 4 + raw.len() / 16 * 12);
    for (line, chunk) in raw.chunks(16).enumerate() {
        out.push_str(&format!("{:08x} ", line * 16));
        for i in 0..16 {
            if i == 8 {
                out.push(' ');
            }
            match chunk.get(i) {
                Some(b) => out.push_str(&format!(" {b:02x}")),
                None => out.push_str("   "),
            }
        }
        out.push_str("  |");
        out.extend(chunk.iter().map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '.'
            }
        }));
        out.push_str("|\n");
    }
    out
}

fn to_usize(offset: u64, len: usize) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX).min(len)
}

/// The text, where each byte of the message landed in it, and the escapes.
struct Encoder {
    text: String,
    /// The UTF-16 offset in `text` of each byte position, `raw.len() + 1`
    /// of them: a range of bytes maps to a range of text.
    offsets: Vec<u32>,
    utf16: u32,
    escapes: Vec<Span>,
}

impl Encoder {
    /// `body`: where the body starts, and its line ending.
    fn run(raw: &[u8], body: Option<(usize, Newline)>) -> Self {
        let mut e = Self {
            text: String::with_capacity(raw.len()),
            offsets: Vec::with_capacity(raw.len() + 1),
            utf16: 0,
            escapes: Vec::new(),
        };
        let mut i = 0;
        while i < raw.len() {
            let lf = matches!(body, Some((start, Newline::Lf)) if i >= start);
            let (width, unit) = unit(&raw[i..], lf);
            for _ in 0..width {
                e.offsets.push(e.utf16);
            }
            match unit {
                Unit::Newline => e.push("\n"),
                Unit::LoneLf => {
                    e.escape("\\x0a");
                    e.push("\n");
                }
                Unit::Char(c) => e.push(c.encode_utf8(&mut [0; 4])),
                Unit::Backslash => e.escape("\\\\"),
                Unit::Escaped => {
                    for b in &raw[i..i + width] {
                        e.escape(&format!("\\x{b:02x}"));
                    }
                }
            }
            i += width;
        }
        e.offsets.push(e.utf16);
        e
    }

    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        self.utf16 += u32::try_from(s.encode_utf16().count()).expect("a few units");
    }

    fn escape(&mut self, s: &str) {
        let start = self.utf16;
        self.push(s);
        self.escapes.push(Span {
            start,
            end: self.utf16,
            kind: SpanKind::Escape,
        });
    }
}

enum Unit {
    /// The line ending a newline stands for here.
    Newline,
    /// An LF where a newline is CRLF: `\x0a` and a newline.
    LoneLf,
    Char(char),
    Backslash,
    /// Bytes shown as `\xHH`.
    Escaped,
}

/// The unit at the start of `rest`, and how many bytes it takes. `lf`: a
/// newline is LF here (an LF body), not CRLF.
fn unit(rest: &[u8], lf: bool) -> (usize, Unit) {
    match rest {
        // In an LF body, LF is the newline and every CR is escaped.
        [b'\n', ..] if lf => (1, Unit::Newline),
        [b'\r', ..] if lf => (1, Unit::Escaped),
        [b'\r', b'\n', ..] => (2, Unit::Newline),
        [b'\n', ..] => (1, Unit::LoneLf),
        [b'\\', ..] => (1, Unit::Backslash),
        [b'\t', ..] => (1, Unit::Char('\t')),
        [b, ..] if b.is_ascii() => {
            if (0x20..0x7f).contains(b) {
                (1, Unit::Char(char::from(*b)))
            } else {
                (1, Unit::Escaped)
            }
        }
        _ => {
            // A UTF-8 sequence is at most 4 bytes; the first char decides.
            let head = &rest[..rest.len().min(4)];
            let valid = match std::str::from_utf8(head) {
                Ok(s) => s,
                Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).expect("valid prefix"),
            };
            match valid.chars().next() {
                Some(c) if shown(c) => (c.len_utf8(), Unit::Char(c)),
                Some(c) => (c.len_utf8(), Unit::Escaped),
                None => (1, Unit::Escaped),
            }
        }
    }
}

/// Whether a non-ASCII character is shown as itself: not a control, and
/// not one that hides or reorders text.
fn shown(c: char) -> bool {
    !(c.is_control()
        || matches!(c,
            '\u{00ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn text(raw: &[u8]) -> (String, Newline) {
        let m = message(raw, MessageKind::Request);
        (m.text, m.body_newline)
    }

    fn back(raw: &[u8]) -> Vec<u8> {
        let (text, newline) = text(raw);
        decode(&text, newline)
    }

    #[test]
    fn an_lf_body_reads_line_by_line() {
        let raw = b"POST /a HTTP/1.1\r\nHost: h\r\n\r\n{\n  \"a\": \"\xff\\\"\r\n}\n";
        assert_eq!(
            text(raw),
            (
                "POST /a HTTP/1.1\nHost: h\n\n{\n  \"a\": \"\\xff\\\\\"\\x0d\n}\n".to_owned(),
                Newline::Lf
            )
        );
        assert_eq!(back(raw), raw);
    }

    #[test]
    fn a_crlf_body_keeps_lone_lfs_visible() {
        let raw = b"POST / HTTP/1.1\r\n\r\na\r\nb\nc\r\n";
        assert_eq!(
            text(raw),
            (
                "POST / HTTP/1.1\n\na\nb\\x0a\nc\n".to_owned(),
                Newline::Crlf
            )
        );
        assert_eq!(back(raw), raw);
    }

    #[test]
    fn a_body_without_line_endings_follows_its_type() {
        let form = b"POST / HTTP/1.1\r\nContent-Type: multipart/form-data; boundary=x\r\n\r\n--x";
        assert_eq!(text(form).1, Newline::Crlf);
        let json = b"POST / HTTP/1.1\r\nContent-Type: application/json\r\n\r\n{}";
        assert_eq!(text(json).1, Newline::Lf);
        // A newline typed in each body is its own ending.
        assert_eq!(
            decode("POST / HTTP/1.1\n\n{\n}", Newline::Lf),
            b"POST / HTTP/1.1\r\n\r\n{\n}"
        );
        assert_eq!(
            decode("POST / HTTP/1.1\n\n--x\n", Newline::Crlf),
            b"POST / HTTP/1.1\r\n\r\n--x\r\n"
        );
    }

    #[test]
    fn a_bare_lf_head_is_visible() {
        let raw = b"GET / HTTP/1.1\nHost: h\n\nbody\n";
        assert_eq!(
            text(raw).0,
            "GET / HTTP/1.1\\x0a\nHost: h\\x0a\n\\x0a\nbody\n"
        );
        assert_eq!(back(raw), raw);
    }

    #[test]
    fn hidden_characters_are_escaped() {
        // A lone CR, NUL, a right-to-left override and a zero-width space.
        let raw = "a\rb\0c\u{202e}d\u{200b}é".as_bytes();
        assert_eq!(encode(raw), "a\\x0db\\x00c\\xe2\\x80\\xaed\\xe2\\x80\\x8bé");
    }

    #[test]
    fn typed_text_is_read_leniently() {
        // Any newline is CRLF in a head; a stray backslash stays.
        assert_eq!(decode("a\nb\rc\r\nd", Newline::Lf), b"a\r\nb\r\nc\r\nd");
        assert_eq!(
            decode("C:\\dir \\x4 \\xZZ \\x41", Newline::Lf),
            b"C:\\dir \\x4 \\xZZ A"
        );
        // \x0a is an LF, with or without the newline that follows it.
        assert_eq!(
            decode("a\\x0a\nb\\x0a\r\nc\\x0ad", Newline::Lf),
            b"a\nb\nc\nd"
        );
    }

    #[test]
    fn parts_are_located_in_the_text() {
        let raw = b"GET /\xff HTTP/1.1\r\nX: \xe9t\xc3\xa9\r\n\r\n";
        let m = message(raw, MessageKind::Request);
        let part = |kind| {
            let s = m.spans.iter().find(|s| s.kind == kind).expect("a span");
            let units: Vec<u16> = m.text.encode_utf16().collect();
            String::from_utf16(&units[s.start as usize..s.end as usize]).unwrap()
        };
        assert_eq!(part(SpanKind::Method), "GET");
        assert_eq!(part(SpanKind::Target), "/\\xff");
        assert_eq!(part(SpanKind::HeaderValue), "\\xe9té");
        assert_eq!(m.headers, [("X".to_owned(), "\\xe9té".to_owned())]);
    }

    #[test]
    fn a_hex_dump() {
        assert_eq!(
            hex_dump(b"GET / HTTP/1.1\r\n\xff"),
            "00000000  47 45 54 20 2f 20 48 54  54 50 2f 31 2e 31 0d 0a  |GET / HTTP/1.1..|\n\
             00000010  ff                                                |.|\n"
        );
    }

    proptest! {
        #[test]
        fn any_bytes_come_back(raw in proptest::collection::vec(any::<u8>(), 0..512)) {
            prop_assert_eq!(back(&raw), raw);
        }

        #[test]
        fn messages_come_back(
            head in "(\\PC|\r\n|\n|\r|\\\\|\\\\x[0-9a-f]{2}){0,32}",
            sep in "(\r\n\r\n|\n\n|\n\r\n|\r\n\n)",
            body in "(\\PC|\r\n|\n|\r|\\\\|\\\\x[0-9a-f]{2}){0,64}",
        ) {
            let raw = [head, sep, body].concat().into_bytes();
            prop_assert_eq!(back(&raw), raw);
        }
    }
}
