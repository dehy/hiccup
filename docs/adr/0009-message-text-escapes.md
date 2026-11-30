# ADR 0009: Messages as text, with escapes

- **Status:** Accepted
- **Date:** 2026-11-30

## Context

The apps show HTTP messages in a text view, and their intercept and Repeater editors (M5, M6) send what is in it. ADR 0003 requires those bytes to be exact. Text views cannot hold every byte:

- They rewrite line endings. Windows' RichEdit even stores a newline as a lone CR.
- They cannot hold invalid UTF-8.
- Some characters are invisible or reorder the text around them: zero-width characters, bidirectional controls, a BOM.

So the apps need one rule to turn bytes into editable text and back, the same in all three, in the core (ADR 0007).

## Options

- **Escapes.** UTF-8 text is shown as is. CRLF is a newline. Everything text cannot hold is `\xHH`, and a backslash is `\\`. The cost: a body with LF line endings, like pretty-printed JSON, shows `\x0a` at each line end.
- **Latin-1, as Burp Suite does by default.** Each byte is one character, so nothing needs escaping. But UTF-8 text shows garbled (`é` becomes `Ã©`), and a lone CR or LF still needs a marker.
- **Newlines follow the message.** As escapes, but a newline means what the message mostly uses: CRLF in the head, LF in an LF-only body. It reads better, but the text alone no longer says what a line break means.

A first version used plain escapes (a lone LF as `\x0a` and a line break everywhere). Escapes are kept, and the body's line ending was added, because a body's line endings belong to its content, not to HTTP.

## Decision

Escapes, with the body's own line ending. The codec is `hiccup_core::text`, and the bindings expose it as `message_text`, `message_bytes` and `hex_dump`.

- **Head and body.** The head runs up to the first empty line (LF or CRLF line endings), by the same rule in both directions.
- **Line endings in the head.** HTTP/1.1 ends head lines with CRLF (RFC 9112), so a newline is CRLF there.
- **Line endings in the body.** A body's line endings belong to its content: LF in most JSON or HTML, CRLF in `multipart/form-data`. So a newline is the body's own ending, `body_newline`: the more common of CRLF and LF in it, or, if it has neither yet, CRLF for `multipart/*` and LF otherwise. It is chosen when the message is opened and kept while it is edited, so typing never changes what the existing lines mean.
- **Bytes to text (`message_text`):**
  - A newline is shown as a line break.
  - The other ending stays visible:
    - a lone LF where a newline is CRLF is `\x0a`, then a line break;
    - a CRLF in an LF body is `\x0d`, then a line break.
  - Printable UTF-8 and tabs are themselves.
  - Every other byte is `\xHH`: a lone CR, invalid UTF-8, control characters, and the characters that hide or reorder text (soft hyphen, zero-width characters, line and paragraph separators, bidirectional controls, word joiners, BOM).
  - A backslash is `\\`.
- **Text to bytes (`message_bytes`, given `body_newline`):**
  - A line break typed in any form (LF, CR, CRLF) is CRLF in the head and `body_newline` in the body.
  - `\xHH` is that byte, and `\\` a backslash. Where a newline is CRLF, `\x0a` also takes the line break that follows it, which only showed the LF.
  - Typed text is read leniently: a backslash followed by anything else is itself, so `C:\dir` needs no escaping.
- **Round trip:** `message_bytes(t.text, t.body_newline)` is `raw` for any bytes, with `t = message_text(raw)`. Property tests check it, on random bytes and on messages mixing every head separator and line ending.
- **Highlighting:** `message_text` also returns where each part of the message is (start line, header names and values, extra bytes, anomalies, escapes) as ranges of the text in UTF-16 code units, from `message.parse`. The apps draw from those ranges and parse nothing.
- **Hex view:** the true bytes, from `hex_dump`.

## Consequences

- The three apps show and edit a message the same way, and anomalies stand out: a lone LF in a head or a bidirectional override in a header is visible, not silent.
- A pretty-printed JSON body reads as it was written, and Enter in it types LF. A head line ends with CRLF when Enter is pressed. A stray ending (a bare LF in a head, a CRLF in an LF body) shows as `\x0a` or `\x0d`.
- The text alone does not say what a line break means in the body: an editor keeps `body_newline` next to it. Changing `Content-Type` while editing does not change it.
- To type the other ending, the user types `\x0a` or `\x0d`.
