// SPDX-License-Identifier: AGPL-3.0-or-later

//! Helpers for a message being edited by hand. Each is opt-in (ADR 0003):
//! the CLI and the apps call it only when the user asks.

use hiccup_control::api::MessageKind;
use hiccup_http::Limits;

/// `raw` with its `Content-Length` set to the length of its body (or one
/// added, if it has a body and none), every other byte as it was. Unchanged
/// if it is already right, chunked, or its head is incomplete.
#[must_use]
pub fn update_content_length(raw: &[u8], kind: MessageKind) -> Vec<u8> {
    let response = matches!(kind, MessageKind::Response);
    hiccup_proxy::update_content_length(raw, response, &Limits::DEFAULT)
        .unwrap_or_else(|| raw.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grown_body_gets_its_length() {
        let edited = b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nrole=admin";
        assert_eq!(
            update_content_length(edited, MessageKind::Request),
            b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nrole=admin"
        );
        let right = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
        assert_eq!(update_content_length(right, MessageKind::Response), right);
    }
}
