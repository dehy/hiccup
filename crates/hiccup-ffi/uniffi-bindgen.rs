// SPDX-License-Identifier: AGPL-3.0-or-later

//! Generates the bindings: `cargo run -p hiccup-ffi --features bindgen --bin
//! uniffi-bindgen -- generate --library <lib> --language swift --out-dir <dir>`.

fn main() {
    uniffi::uniffi_bindgen_main();
}
