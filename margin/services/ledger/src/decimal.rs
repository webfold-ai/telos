//! The money type. There is one: `telos_policy::Dec`, and this module re-exports it.
//!
//! margin used to carry its own copy of this type (identical, down to the tests) next to the policy crate's.
//! Two copies meant two distinct types, so every call from the ledger side into the policy gate needed a
//! converter. With the policy gate merged into telos there is one definition and nothing to convert; its tests
//! live with it in `telos-policy/src/dec.rs`.
pub use telos_policy::dec::{Dec, ParseDecError};
