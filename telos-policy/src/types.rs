//! Shared types: capabilities, principals, proposals, decisions.
//! Mirrors packages/schemas/action-proposal.schema.json (margin's schema).

use crate::dec::Dec;

pub fn dec(s: &str) -> Dec {
    Dec::from_strict(s).unwrap_or(Dec::ZERO)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Capability {
    pub name: String,
    pub side_effects: Vec<String>,
    pub max_unit_cost: Dec,
}

impl Capability {
    pub fn circle_x402_pay() -> Self {
        Self {
            name: "circle.x402.pay".into(),
            side_effects: vec!["payment".into(), "external_state".into()],
            max_unit_cost: dec("2.00"),
        }
    }

    pub fn circle_wallet_transfer() -> Self {
        Self {
            name: "circle.wallet.transfer".into(),
            side_effects: vec![
                "payment".into(),
                "external_state".into(),
                "irreversible".into(),
            ],
            max_unit_cost: dec("5.00"),
        }
    }

    pub fn read_only(name: &str) -> Self {
        Self {
            name: format!("local.{name}"),
            side_effects: vec![],
            max_unit_cost: Dec::ZERO,
        }
    }
}
