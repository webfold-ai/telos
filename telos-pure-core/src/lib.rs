//! `#[pure_core]` — the register marker (`docs/PROOF.md` §2, W15-T6).
//!
//! A no-op attribute macro. Its only job is to be greppable: every function that
//! carries it MUST have exactly one row in `proof/register.toml` with a frozen
//! proof-repo artifact hash, and every row MUST name a function that carries it.
//! `scripts/proof-register.py` enforces both directions; the gate is static and
//! toolchain-independent (no Charon/Aeneas/Lean needed to run it).

use proc_macro::TokenStream;

/// Mark a pure decision function as belonging to the proof register.
///
/// Inert at compile time — the item is returned unchanged.
#[proc_macro_attribute]
pub fn pure_core(_attr: TokenStream, item: TokenStream) -> TokenStream {
    item
}
