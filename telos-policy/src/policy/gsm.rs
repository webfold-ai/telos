//! Native gateway-status lookup for the Telos routing interface.
//!
//! The caller supplies its rule store. Matching uses the complete connector,
//! flow, sub-flow, code and message key, with an issuer-specific key tried
//! before the connector error. No external rule database is bundled here.

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GsmDecision {
    Retry,
    #[default]
    DoDefault,
}

impl fmt::Display for GsmDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Retry => "retry",
            Self::DoDefault => "do_default",
        })
    }
}

impl FromStr for GsmDecision {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "do_default" => Ok(Self::DoDefault),
            "retry" => Ok(Self::Retry),
            _ => Err(value.to_owned()),
        }
    }
}

/// A caller-owned routing rule. Storage metadata stays available to the caller;
/// the routing response contains only the decision, flags and unified details.
#[derive(Debug, Clone, Default)]
pub struct GsmRule {
    pub connector: String,
    pub flow: String,
    pub sub_flow: String,
    pub code: String,
    pub message: String,
    pub status: String,
    pub router_error: Option<String>,
    pub decision: GsmDecision,
    pub step_up_possible: bool,
    pub clear_pan_possible: bool,
    pub alternate_network_possible: bool,
    pub feature_data_raw: Option<String>,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub error_category: Option<String>,
    pub standardised_code: Option<String>,
    pub description: Option<String>,
    pub user_guidance_message: Option<String>,
    pub feature: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GsmErrorInfo {
    pub connector: String,
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub sub_flow: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub issuer_error_code: Option<String>,
    pub card_network: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GsmInfo {
    pub decision: String,
    pub step_up_possible: bool,
    pub clear_pan_possible: bool,
    pub alternate_network_possible: bool,
    pub unified_code: Option<String>,
    pub unified_message: Option<String>,
    pub error_category: Option<String>,
    pub standardised_code: Option<String>,
    pub description: Option<String>,
    pub user_guidance_message: Option<String>,
}

/// Resolve one exact five-part key without performing a policy decision.
/// Authorization remains the responsibility of `routing::decide`.
pub trait GsmLookup {
    fn find_gsm_rule(
        &self,
        connector: &str,
        flow: &str,
        sub_flow: &str,
        code: &str,
        message: &str,
    ) -> Option<&GsmRule>;
}

pub fn get_gsm_rule<'a, S: GsmLookup>(store: &'a S, error: &GsmErrorInfo) -> Option<&'a GsmRule> {
    let issuer = error
        .card_network
        .as_deref()
        .zip(error.issuer_error_code.as_deref())
        .map(|(network, code)| format!("Network:{network}|IssuerCode:{code:0>2}"));
    let connector = (
        error.error_code.as_deref().unwrap_or_default(),
        error.error_message.as_deref().unwrap_or_default(),
    );
    issuer
        .as_deref()
        .map(|key| (key, key))
        .into_iter()
        .chain(std::iter::once(connector))
        .find_map(|(code, message)| {
            store.find_gsm_rule(
                &error.connector,
                &error.flow,
                &error.sub_flow,
                code,
                message,
            )
        })
}

impl From<&GsmRule> for GsmInfo {
    fn from(rule: &GsmRule) -> Self {
        Self {
            decision: rule.decision.to_string(),
            step_up_possible: rule.step_up_possible,
            clear_pan_possible: rule.clear_pan_possible,
            alternate_network_possible: rule.alternate_network_possible,
            unified_code: rule.unified_code.clone(),
            unified_message: rule.unified_message.clone(),
            error_category: rule.error_category.clone(),
            standardised_code: rule.standardised_code.clone(),
            description: rule.description.clone(),
            user_guidance_message: rule.user_guidance_message.clone(),
        }
    }
}

pub fn lookup_from_error_info<S: GsmLookup>(store: &S, error: &GsmErrorInfo) -> Option<GsmInfo> {
    get_gsm_rule(store, error).map(GsmInfo::from)
}
