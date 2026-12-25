//! Goldfish review flow for the Peregrine coding agent.
//!
//! An *elephant* (the agent holding the conversation) drafts; *goldfish*
//! reviewers run in fresh contexts and see only the draft and the source it
//! references. Absorbed from google/elephant-goldfish-model (Apache-2.0); see
//! `NOTICE`.
//!
//! * [`persona`]: reviewer personas and document standards (static `.md`,
//!   embedded).
//! * [`context`]: [`context::ReviewerContext`], the only thing a reviewer is
//!   given. It has no way to carry a conversation.
//! * [`review_loop`]: the loop (retry once then `not_run`, two clean rounds, 5
//!   round cap).
//! * [`record`]: the `caretaker.review-loop/1` record that Peregrine/caretaker
//!   verifies.

#![forbid(unsafe_code)]

pub mod context;
pub mod persona;
pub mod record;
pub mod review_loop;
