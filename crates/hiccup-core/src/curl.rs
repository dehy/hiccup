// SPDX-License-Identifier: AGPL-3.0-or-later

//! A request as a `curl` command, for "copy as curl".
//!
//! curl rebuilds the request, so this is an approximation: it keeps the
//! method, URL, headers and body, not the exact bytes (header case and
//! order survive; line endings, folding and framing do not). The command is
//! safe to paste: every argument is quoted for POSIX shells, and nothing in
//! the request can make curl read a local file.

use hiccup_http::{Framing, Limits, RequestHead, dechunk};

/// The `curl` command sending `request` (as recorded, head and body) to
/// `upstream` (`host:port`), over TLS if `tls`.
///
/// # Errors
///
/// Fails, with a sentence for humans, if the head is incomplete or the
/// request cannot be given to curl (a NUL byte, a `CONNECT`).
pub fn command(request: &[u8], tls: bool, upstream: &str) -> Result<String, String> {
    let head = RequestHead::parse(request, &Limits::DEFAULT)
        .map_err(|e| e.to_string())?
        .ok_or("the request head is incomplete")?;
    let rest = &request[head.len()..];
    let body = match head.framing().framing {
        Framing::NoBody | Framing::Tunnel => &[][..],
        Framing::Length(n) => &rest[..usize::try_from(n).map_or(rest.len(), |n| n.min(rest.len()))],
        Framing::UntilClose => rest,
        Framing::Chunked => {
            &dechunk(rest, Limits::DEFAULT)
                .map_err(|e| e.to_string())?
                .data[..]
        }
    };
    let url = url(head.target(), tls, upstream).ok_or("curl cannot send this request target")?;

    let method = head.method();
    let mut args = Vec::new();
    // curl's own defaults: GET without a body, POST with one.
    let default = if body.is_empty() {
        &b"GET"[..]
    } else {
        b"POST"
    };
    if method != default {
        args.extend([b"-X".to_vec(), method.to_vec()]);
    }
    if head.version() == Some(b"HTTP/1.0") {
        args.push(b"--http1.0".to_vec());
    } else if tls {
        // Not HTTP/2, which curl would negotiate.
        args.push(b"--http1.1".to_vec());
    }
    for header in head.headers() {
        // curl frames the body itself.
        if header.is("content-length") || header.is("transfer-encoding") {
            continue;
        }
        let mut line = header.name().to_vec();
        line.extend_from_slice(b": ");
        line.extend_from_slice(&header.value_unfolded());
        // `-H @file` reads headers from a file.
        if line.starts_with(b"@") {
            return Err("a header name starts with @, which curl reads as a file".into());
        }
        args.extend([b"-H".to_vec(), line]);
    }
    if !body.is_empty() {
        // --data-raw, unlike --data-binary, never reads `@file`.
        args.extend([b"--data-raw".to_vec(), body.to_vec()]);
    }
    args.push(url);

    let mut out = String::from("curl");
    for arg in &args {
        if arg.contains(&0) {
            return Err("the request contains a NUL byte, which a command line cannot hold".into());
        }
        out.push(' ');
        out.push_str(&quote(arg));
    }
    Ok(out)
}

/// The URL: the target if absolute, else built from the `Host` header (or
/// the upstream) and the path. `None` for `CONNECT` and `*` targets.
fn url(target: &[u8], tls: bool, upstream: &str) -> Option<Vec<u8>> {
    let lower = target.to_ascii_lowercase();
    if lower.starts_with(b"http://") || lower.starts_with(b"https://") {
        return Some(target.to_vec());
    }
    if !target.starts_with(b"/") {
        return None;
    }
    let mut url = if tls {
        b"https://".to_vec()
    } else {
        b"http://".to_vec()
    };
    let default_port = if tls { ":443" } else { ":80" };
    url.extend_from_slice(
        upstream
            .strip_suffix(default_port)
            .unwrap_or(upstream)
            .as_bytes(),
    );
    url.extend_from_slice(target);
    Some(url)
}

/// `arg` for a POSIX shell: bare when it is only safe characters, in single
/// quotes when printable ASCII, else as `$'…'` with `\xHH` escapes (bash,
/// zsh, ksh).
fn quote(arg: &[u8]) -> String {
    let safe = |b: &u8| b.is_ascii_alphanumeric() || b"-_./:=%+,@".contains(b);
    if !arg.is_empty() && arg.iter().all(safe) {
        return String::from_utf8_lossy(arg).into_owned();
    }
    if arg.iter().all(|b| (0x20..0x7f).contains(b)) {
        return format!("'{}'", String::from_utf8_lossy(arg).replace('\'', r"'\''"));
    }
    let mut out = String::from("$'");
    for &b in arg {
        match b {
            b'\\' => out.push_str(r"\\"),
            b'\'' => out.push_str(r"\'"),
            0x20..0x7f => out.push(char::from(b)),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::command;

    #[test]
    fn a_get_in_a_tls_tunnel() {
        let req = b"GET /a?b=1 HTTP/1.1\r\nHost: example.com\r\nUser-Agent: x\r\n\r\n";
        assert_eq!(
            command(req, true, "example.com:443").unwrap(),
            "curl --http1.1 -H 'Host: example.com' -H 'User-Agent: x' 'https://example.com/a?b=1'"
        );
    }

    #[test]
    fn a_post_with_an_absolute_target() {
        let req = b"POST http://h/login HTTP/1.1\r\nHost: h\r\nContent-Length: 9\r\n\r\nu=a&p='b'";
        assert_eq!(
            command(req, false, "h:80").unwrap(),
            r#"curl -H 'Host: h' --data-raw 'u=a&p='\''b'\''' http://h/login"#
        );
    }

    #[test]
    fn a_chunked_body_is_decoded_and_the_method_kept() {
        let req = b"PUT /x HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n\xffab\r\n0\r\n\r\n";
        assert_eq!(
            command(req, false, "h:80").unwrap(),
            r"curl -X PUT -H 'Host: h' --data-raw $'\xffab' http://h/x"
        );
    }

    #[test]
    fn a_body_starting_with_at_is_sent_not_read() {
        let req = b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 11\r\n\r\n@/etc/hosts";
        let curl = command(req, false, "h:80").unwrap();
        assert!(curl.contains("--data-raw @/etc/hosts"), "{curl}");
    }

    #[test]
    fn what_curl_cannot_send_is_refused() {
        assert!(command(b"GET / HTTP/1.1\r\nX: a\0b\r\n\r\n", false, "h:80").is_err());
        assert!(command(b"GET / HTTP/1.1\r\n@h: a\r\n\r\n", false, "h:80").is_err());
        assert!(command(b"CONNECT h:443 HTTP/1.1\r\n\r\n", false, "h:443").is_err());
        assert!(command(b"GET / HTTP/1.1\r\nHost: h\r\n", false, "h:80").is_err());
    }
}
