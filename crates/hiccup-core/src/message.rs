// SPDX-License-Identifier: AGPL-3.0-or-later

//! `message.parse`: where the parts of a message are, for viewers and
//! editors, read by the proxy's own parser.

use hiccup_control::RpcError;
use hiccup_control::api::{
    AnomalyView, ByteRange, HeaderView, MessageKind, MessageParseParams, MessageView,
};
use hiccup_http::{Anomaly, Head, Limits, Request, RequestHead, Response, ResponseHead, Span};

pub(crate) fn parse(params: &MessageParseParams) -> Result<MessageView, RpcError> {
    let raw = data_encoding::BASE64
        .decode(params.raw.as_bytes())
        .map_err(|_| RpcError::invalid_params("`raw` is not valid base64"))?;
    view(&raw, params.kind)
}

fn view(raw: &[u8], kind: MessageKind) -> Result<MessageView, RpcError> {
    let limits = Limits::DEFAULT;
    let too_large = |e: hiccup_http::Error| RpcError::invalid_params(e.to_string());
    let head_of = |buf: &[u8]| -> Result<Option<Parsed>, RpcError> {
        Ok(match kind {
            MessageKind::Request => RequestHead::parse(buf, &limits)
                .map_err(too_large)?
                .map(Parsed::Request),
            MessageKind::Response => ResponseHead::parse(buf, &limits)
                .map_err(too_large)?
                .map(Parsed::Response),
        })
    };
    // A head being typed has no empty line yet: read it as if it had one,
    // and keep only what falls in the bytes given.
    let (head, head_complete) = match head_of(raw)? {
        Some(head) => (head, true),
        None => {
            let padded = [raw, b"\r\n\r\n"].concat();
            match head_of(&padded)? {
                Some(head) => (head, false),
                // Nothing but empty lines yet, e.g. an editor just cleared.
                None => return Ok(empty(raw.len())),
            }
        }
    };
    let len = raw.len();
    let range = |s: Span| ByteRange {
        start: s.start.min(len) as u64,
        end: s.end.min(len) as u64,
    };
    let base: &Head = head.base();
    let start_line = match &head {
        Parsed::Request(h) => {
            let (method, target, version) = h.request_line_spans();
            [Some(method), Some(target), version]
                .into_iter()
                .flatten()
                .collect()
        }
        Parsed::Response(h) => {
            let (version, status, reason) = h.status_line_spans();
            vec![version, status, reason]
        }
    };
    let headers = base
        .headers()
        .map(|h| {
            let f = h.field();
            HeaderView {
                name: range(f.name),
                value: range(f.value),
                line: range(f.raw),
            }
        })
        .collect();
    let mut anomalies: Vec<(Anomaly, usize)> = base.anomalies().iter().map(|a| (*a, 0)).collect();
    let head_len = base.len().min(len);
    let (mut body, mut body_error, mut extra) = (Span::new(head_len, len), None, None);
    if head_complete {
        let message = match kind {
            MessageKind::Request => Request::parse(raw, &limits, true)
                .map(|m| m.map(|m| (m.len(), m.body_anomalies().to_vec()))),
            MessageKind::Response => Response::parse(raw, b"GET", &limits, true)
                .map(|m| m.map(|m| (m.len(), m.body_anomalies().to_vec()))),
        };
        match message {
            Ok(Some((end, body_anomalies))) => {
                body = Span::new(head_len, end);
                anomalies.extend(body_anomalies.into_iter().map(|a| (a, head_len)));
                extra = (end < len).then(|| range(Span::new(end, len)));
            }
            Ok(None) => {}
            Err(e) => body_error = Some(e.to_string()),
        }
    }
    Ok(MessageView {
        start_line: start_line.into_iter().map(range).collect(),
        headers,
        head_complete,
        body: range(body),
        body_error,
        extra,
        anomalies: anomalies
            .into_iter()
            .filter(|(a, offset)| a.span.start + offset < len || a.span.is_empty())
            .map(|(a, offset)| AnomalyView {
                kind: snake_case(&format!("{:?}", a.kind)),
                at: range(Span::new(a.span.start + offset, a.span.end + offset)),
            })
            .collect(),
    })
}

fn empty(len: usize) -> MessageView {
    let end = ByteRange {
        start: len as u64,
        end: len as u64,
    };
    MessageView {
        start_line: Vec::new(),
        headers: Vec::new(),
        head_complete: false,
        body: end,
        body_error: None,
        extra: None,
        anomalies: Vec::new(),
    }
}

enum Parsed {
    Request(RequestHead),
    Response(ResponseHead),
}

impl Parsed {
    fn base(&self) -> &Head {
        match self {
            Self::Request(h) => h,
            Self::Response(h) => h,
        }
    }
}

/// `WhitespaceBeforeColon` → `whitespace_before_colon`.
fn snake_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{MessageKind, view};

    fn text(raw: &[u8], r: hiccup_control::api::ByteRange) -> &str {
        std::str::from_utf8(&raw[r.start as usize..r.end as usize]).unwrap()
    }

    #[test]
    fn a_request_is_located_part_by_part() {
        let raw = b"POST /login HTTP/1.1\r\nHost : a.test\r\nContent-Length: 2\r\n\r\nhiGET / HTTP/1.1\r\n\r\n";
        let v = view(raw, MessageKind::Request).unwrap();
        let parts: Vec<_> = v.start_line.iter().map(|r| text(raw, *r)).collect();
        assert_eq!(parts, ["POST", "/login", "HTTP/1.1"]);
        assert_eq!(text(raw, v.headers[0].name), "Host ");
        assert_eq!(text(raw, v.headers[0].value), "a.test");
        assert_eq!(text(raw, v.headers[1].line), "Content-Length: 2\r\n");
        assert!(v.head_complete);
        assert_eq!(text(raw, v.body), "hi");
        assert_eq!(
            text(raw, v.extra.unwrap()),
            "GET / HTTP/1.1\r\n\r\n",
            "smuggled"
        );
        assert_eq!(v.anomalies[0].kind, "whitespace_before_colon");
    }

    #[test]
    fn a_head_being_typed_and_a_short_body_are_still_shown() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Le";
        let v = view(raw, MessageKind::Response).unwrap();
        assert!(!v.head_complete);
        assert_eq!(text(raw, v.start_line[2]), "OK");
        assert_eq!(text(raw, v.headers[0].line), "Content-Le", "clipped");
        assert_eq!(v.body.start, raw.len() as u64);

        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort";
        let v = view(raw, MessageKind::Response).unwrap();
        assert!(v.body_error.is_some());
        assert_eq!(text(raw, v.body), "short");
    }

    #[test]
    fn nothing_but_empty_lines_is_an_empty_message() {
        for raw in [&b""[..], b"\n", b"\r\n\r\n\r\n"] {
            let v = view(raw, MessageKind::Request).unwrap();
            assert!(v.start_line.is_empty() && !v.head_complete, "{raw:?}");
        }
    }

    #[test]
    fn chunked_body_anomalies_point_into_the_message() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2 \r\nhi\r\n0\r\n\r\n";
        let v = view(raw, MessageKind::Response).unwrap();
        let chunk = v
            .anomalies
            .iter()
            .find(|a| a.kind == "chunk_size_whitespace")
            .unwrap();
        assert!(chunk.at.start >= v.body.start, "{v:?}");
    }
}
