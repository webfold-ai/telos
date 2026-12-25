//! Hash utilities for the SBH audit chain. Currently a single helper
//! (`short_hash` — truncated SHA-256 to 4 bytes / 32 bits) for the
//! per-line tamper-evidence anchor. The chain's full security comes
//! from the append-only invariant + chained anchor, not from the bit
//! width of each anchor.

/// Truncated SHA-256 — 4 bytes. Anti-rollback derives from the chain,
/// not from the per-anchor bit width, so 32 bits is enough to detect
/// single-line tampering with cryptographic precision.
pub fn short_hash(data: &[u8]) -> [u8; 4] {
	let mut h = [0u8; 4];
	let full = sha256(data);
	h.copy_from_slice(&full[..4]);
	h
}

/// Full SHA-256. Public so the rest of peregrine (or future hash
/// utilities) can reuse the same primitive. Mirror of
/// `kleis::sha256::sha256` (the credential plane's reference
/// implementation, FIPS 180-4 conformant).
pub fn sha256(data: &[u8]) -> [u8; 32] {
	crate::kleis::sha256::sha256(data)
}

/// Genesis hash — the truncated SHA-256 of the empty string. The
/// first line of every chain uses this as its `prev` anchor so
/// auditors know where the chain starts. Re-exposed here (not
/// only inside `decision_record`) so other Peregrine surfaces
/// building their own hash-chained AOFs (the bench loop, the
/// gate events ledger) can use the same anchor convention.
pub fn genesis() -> [u8; 4] {
	short_hash(b"")
}

/// Decode a lowercase hex string to bytes. The hash chain only
/// ever writes 8-char hex (4 bytes), but the decoder is general for
/// reuse elsewhere. Returns `Err` on any non-lowercase-hex or odd
/// length — strict to make the chain's `prev:` invariant testable.
pub fn decode_hex(s: &str) -> std::result::Result<Vec<u8>, &'static str> {
	if !s.len().is_multiple_of(2) {
		return Err("odd length");
	}
	let mut out = Vec::with_capacity(s.len() / 2);
	let bytes = s.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		let hi = hex_nibble(bytes[i])?;
		let lo = hex_nibble(bytes[i + 1])?;
		out.push((hi << 4) | lo);
		i += 2;
	}
	Ok(out)
}

fn hex_nibble(b: u8) -> std::result::Result<u8, &'static str> {
	match b {
		b'0'..=b'9' => Ok(b - b'0'),
		b'a'..=b'f' => Ok(b - b'a' + 10),
		_ => Err("non-lowercase-hex"),
	}
}
