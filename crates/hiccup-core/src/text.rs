// SPDX-License-Identifier: AGPL-3.0-or-later

//! A message as editable text, and back, byte for byte.
//!
//! Text widgets rewrite line endings and cannot hold invalid UTF-8, so the
//! apps show a message through this codec:
//!
//! - CRLF is a newline, and a newline typed in any form (LF, CR, CRLF)
//!   becomes CRLF again;
//! - a lone LF is `\x0a` followed by a newline, so LF-only text (a JSON
//!   body) still reads line by line; `\x0a` swallows the newline after it;
//! - printable UTF-8 and tabs are themselves;
//! - every other byte is `\xHH`: a lone CR, invalid UTF-8, control
//!   characters, and invisible characters that would hide or reorder text
//!   (zero-width, bidirectional controls);
//! - a backslash is `\\`.
//!
//! [`decode`] reverses [`encode`] exactly. Typed text is read leniently: a
//! backslash not followed by `\` or `x` and two hex digits is itself.

use hiccup_control::api::{MessageKind, MessageParseParams};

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
    /// The message, as [`encode`] writes it.
    pub text: String,
    /// Its parts, then its anomalies, then its escapes.
    pub spans: Vec<Span>,
    /// Each header's name and value, as text.
    pub headers: Vec<(String, String)>,
}

/// `raw` as text: see the module.
#[must_use]
pub fn encode(raw: &[u8]) -> String {
    Encoder::run(raw).text
}

/// The bytes `text` stands for: see the module.
#[must_use]
pub fn decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.extend_from_slice(b"\r\n");
            }
            '\n' => out.extend_from_slice(b"\r\n"),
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
                        // The line break that shows a lone LF is not a byte.
                        if byte == b'\n' {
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
    }
    out
}

/// `raw` as text, with the parts `message.parse` finds located in it. A
/// message it cannot parse (a head too large) gets only its escapes.
#[must_use]
pub fn message(raw: &[u8], kind: MessageKind) -> MessageText {
    let encoded = Encoder::run(raw);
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
    fn run(raw: &[u8]) -> Self {
        let mut e = Self {
            text: String::with_capacity(raw.len()),
            offsets: Vec::with_capacity(raw.len() + 1),
            utf16: 0,
            escapes: Vec::new(),
        };
        let mut i = 0;
        while i < raw.len() {
            let (width, unit) = unit(&raw[i..]);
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
    /// CRLF.
    Newline,
    /// An LF without its CR: `\x0a` and a newline.
    LoneLf,
    Char(char),
    Backslash,
    /// Bytes shown as `\xHH`.
    Escaped,
}

/// The unit at the start of `rest`, and how many bytes it takes.
fn unit(rest: &[u8]) -> (usize, Unit) {
    match rest {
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

    #[test]
    fn a_request_reads_as_text() {
        let raw = b"POST /a HTTP/1.1\r\nHost: h\r\n\r\n{\"a\":1,\n\"b\":\"\xff\\\"}";
        assert_eq!(
            encode(raw),
            "POST /a HTTP/1.1\nHost: h\n\n{\"a\":1,\\x0a\n\"b\":\"\\xff\\\\\"}"
        );
        assert_eq!(decode(&encode(raw)), raw);
    }

    #[test]
    fn hidden_characters_are_escaped() {
        // A lone CR, NUL, a right-to-left override and a zero-width space.
        let raw = "a\rb\0c\u{202e}d\u{200b}é".as_bytes();
        assert_eq!(encode(raw), "a\\x0db\\x00c\\xe2\\x80\\xaed\\xe2\\x80\\x8bé");
    }

    #[test]
    fn typed_text_is_read_leniently() {
        // Any newline is CRLF; a stray backslash stays.
        assert_eq!(decode("a\nb\rc\r\nd"), b"a\r\nb\r\nc\r\nd");
        // \x0a is an LF, with or without the newline that follows it.
        assert_eq!(decode("a\\x0a\nb\\x0a\r\nc\\x0ad\\x0a\n\ne"), b"a\nb\nc\nd\n\r\ne");
        assert_eq!(decode("C:\\dir \\x4 \\xZZ \\x41"), b"C:\\dir \\x4 \\xZZ A");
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
            prop_assert_eq!(decode(&encode(&raw)), raw);
        }

        #[test]
        fn mostly_text_comes_back(s in "(\\PC|\r\n|\n|\r|\\\\|\\\\x[0-9a-f]{2}){0,64}") {
            let raw = s.into_bytes();
            prop_assert_eq!(decode(&encode(&raw)), raw);
        }
    }
}
