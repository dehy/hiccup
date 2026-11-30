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
- **Newlines follow the message.** As escapes, but a newline means what the message mostly uses: CRLF in the head, LF in an LF-only body. It reads better, but the rule is harder to see, and an edit can change what a newline means.

## Decision

Escapes, in `hiccup_core::text`, which the bindings expose as `message_text`, `message_bytes` and `hex_dump`.

- **Bytes to text (`message_text`):**
  - CRLF is a newline.
  - A lone LF is `\x0a` followed by a newline. The marker keeps it apart from CRLF; the newline keeps an LF-only body, like pretty-printed JSON, readable line by line.
  - Printable UTF-8 and tabs are themselves.
  - Every other byte is `\xHH`: a lone CR, invalid UTF-8, control characters, and the characters that hide or reorder text (soft hyphen, zero-width characters, line and paragraph separators, bidirectional controls, word joiners, BOM).
  - A backslash is `\\`.
- **Text to bytes (`message_bytes`):**
  - A newline in any form (LF, CR, CRLF) is CRLF.
  - `\xHH` is that byte, and `\\` a backslash. `\x0a` also takes the newline that follows it, if any: that newline only shows the LF.
  - Typed text is read leniently: a backslash followed by anything else is itself, so `C:\dir` needs no escaping.
- **Round trip:** `message_bytes(message_text(raw).text)` is `raw` for any bytes, and a property test checks it.
- **Highlighting:** `message_text` also returns where each part of the message is (start line, header names and values, extra bytes, anomalies, escapes) as ranges of the text in UTF-16 code units, from `message.parse`. The apps draw from those ranges and parse nothing.
- **Hex view:** the true bytes, from `hex_dump`.

## Consequences

- The three apps show and edit a message the same way, and anomalies stand out: a lone LF in a head or a bidirectional override in a header is visible, not silent.
- Typing a newline always gives CRLF. To send a bare LF, the user types `\x0a`.
- An LF-only body reads line by line, with a `\x0a` at the end of each line. A read-only "pretty" view of the body can come later, without changing what the editor sends.
