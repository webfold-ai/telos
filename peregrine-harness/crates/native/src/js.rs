//! Minimal js-string decoders — the subset `snapcompact.rs` uses.
//!
//! Same shape as pi-natives's own `js.rs` (473 LoC with an ARENA-backed
//! buffer) but backed by a plain `Vec<u8>`, which is what the peregrine
//! napi crate needs. Zero-dep on the pi_shell/ARENA machinery.

use napi::{JsString, Result};
// `Latin1String` lives behind napi's `latin1` feature (see napi's own
// string.rs; the peregrine napi crate enables it). A JS-safe String that
// encodes as Latin-1 on the wire — no UTF-16 surrogate pairs.
pub use napi::bindgen_prelude::Latin1String;

/// A validated UTF-8 String, owned (no arena lifetime).
pub struct Utf8(pub String);

impl std::ops::Deref for Utf8 {
	type Target = str;
	fn deref(&self) -> &Self::Target { &self.0 }
}

/// Decode a `JsString` into an owned `Utf8`.
/// The real pi-natives version walks an ARENA; this copies straight into
/// a String (one alloc per call — same cost, no arena bookkeeping).
#[inline]
pub fn utf8(value: JsString) -> Result<Utf8> {
	// JsStringUtf8::take() yields a Vec<u8>; decode to a String.
	let bytes = value.into_utf8()?.take();
	let s = String::from_utf8(bytes).map_err(|e| {
		napi::Error::from_reason(format!("invalid utf-8 in JsString: {e}"))
	})?;
	Ok(Utf8(s))
}
