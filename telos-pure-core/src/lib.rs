//! The pure half of the one core.
//!
//! Two things live here, both pure functions of bytes already in hand:
//!
//! - [`pure_core`] - the register marker (`docs/PROOF.md` §2, W15-T6). It is a
//!   proc macro, so it lives in its own crate (`macros/`) and is re-exported
//!   here: a proc-macro crate cannot export ordinary items, and this crate is
//!   where the pure code lives. Every function that carries it MUST have
//!   exactly one row in `proof/register.toml` with a frozen proof-repo artifact
//!   hash, and every row MUST name a function that carries it.
//!   `scripts/proof-register.py` enforces both directions; the gate is static
//!   and toolchain-independent (no Charon/Aeneas/Lean needed to run it).
//! - [`hash`] - the one SHA-256 owner: the streaming instrument, the one-shot
//!   digest and its hex spelling. `telos-core` re-exports it, so the store's
//!   digest chain, the canonical fold hash and the harness's document digests
//!   all read one verified implementation rather than a second copy.

pub mod hash;

pub use telos_pure_core_macros::pure_core;
