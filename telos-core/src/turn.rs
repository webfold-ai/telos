//! The one input union (`docs/ARCHITECTURE.md` §11).
//!
//! A user message, a steer, a child-session event, a model switch, a
//! cancellation and a scheduled tick all take the same path into the loop;
//! `telos_agent::types` re-exports this so the agent paths are unchanged.

use serde::{Deserialize, Serialize};

/// The one input union (`docs/ARCHITECTURE.md` §11): a user message, a steer,
/// a child-session event, a model switch, a cancellation and a scheduled tick
/// all take the same path into the loop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnInput {
    User {
        text: String,
    },
    Steer {
        text: String,
    },
    ChildEvent {
        child: String,
        payload: serde_json::Value,
    },
    ModelSwitch {
        model: String,
    },
    Cancel,
    Scheduled {
        job: String,
    },
}
