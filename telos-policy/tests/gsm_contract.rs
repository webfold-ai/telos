//! Synthetic routing contracts, first checked against the previous dependency.
use std::cell::RefCell;
use telos_policy::policy::gsm::{
    get_gsm_rule, lookup_from_error_info, GsmDecision, GsmErrorInfo, GsmLookup, GsmRule,
};
use telos_policy::policy::routing;
use telos_policy::{ActionProposal, AgentContext, Dec, PolicyEngine, UNLIMITED_JDM};

#[derive(Default)]
struct Store {
    rules: Vec<GsmRule>,
    calls: RefCell<Vec<(String, String)>>,
}

impl GsmLookup for Store {
    fn find_gsm_rule(
        &self,
        connector: &str,
        flow: &str,
        sub_flow: &str,
        code: &str,
        message: &str,
    ) -> Option<&GsmRule> {
        self.calls.borrow_mut().push((code.into(), message.into()));
        self.rules.iter().find(|rule| {
            (
                rule.connector.as_str(),
                rule.flow.as_str(),
                rule.sub_flow.as_str(),
                rule.code.as_str(),
                rule.message.as_str(),
            ) == (connector, flow, sub_flow, code, message)
        })
    }
}

fn rule(code: &str, message: &str, decision: GsmDecision) -> GsmRule {
    GsmRule {
        connector: "synthetic".into(),
        flow: "authorize".into(),
        sub_flow: "test".into(),
        code: code.into(),
        message: message.into(),
        status: "failure".into(),
        router_error: None,
        decision,
        step_up_possible: false,
        clear_pan_possible: false,
        alternate_network_possible: false,
        feature_data_raw: None,
        unified_code: None,
        unified_message: None,
        error_category: None,
        standardised_code: None,
        description: None,
        user_guidance_message: None,
        feature: None,
    }
}

fn error() -> GsmErrorInfo {
    GsmErrorInfo {
        connector: "synthetic".into(),
        flow: "authorize".into(),
        sub_flow: "test".into(),
        error_code: Some("C1".into()),
        error_message: Some("connector message".into()),
        issuer_error_code: None,
        card_network: None,
    }
}

#[test]
fn issuer_hit_precedes_connector_and_uses_the_key_twice() {
    let key = "Network:VISA|IssuerCode:05";
    let store = Store {
        rules: vec![
            rule("C1", "connector message", GsmDecision::DoDefault),
            rule(key, key, GsmDecision::Retry),
        ],
        ..Store::default()
    };
    let mut input = error();
    input.card_network = Some("VISA".into());
    input.issuer_error_code = Some("5".into());
    assert_eq!(
        lookup_from_error_info(&store, &input).unwrap().decision,
        "retry"
    );
    assert_eq!(*store.calls.borrow(), vec![(key.into(), key.into())]);
}

#[test]
fn missing_or_unknown_issuer_falls_back_without_cross_network_matching() {
    for (network, code) in [
        (None, Some("5")),
        (Some("VISA"), None),
        (None, None),
        (Some("VISA"), Some("99")),
        (Some("visa"), Some("5")),
    ] {
        let store = Store {
            rules: vec![
                rule("C1", "connector message", GsmDecision::DoDefault),
                rule(
                    "Network:VISA|IssuerCode:05",
                    "Network:VISA|IssuerCode:05",
                    GsmDecision::Retry,
                ),
            ],
            ..Store::default()
        };
        let mut input = error();
        input.card_network = network.map(str::to_owned);
        input.issuer_error_code = code.map(str::to_owned);
        assert_eq!(
            lookup_from_error_info(&store, &input).unwrap().decision,
            "do_default"
        );
        assert_eq!(
            store.calls.borrow().last().unwrap(),
            &("C1".into(), "connector message".into())
        );
    }
}

#[test]
fn issuer_padding_preserves_long_and_unicode_codes() {
    for (input_code, expected) in [("", "00"), ("05", "05"), ("105", "105"), ("é", "0é")] {
        let key = format!("Network:test|IssuerCode:{expected}");
        let store = Store {
            rules: vec![rule(&key, &key, GsmDecision::Retry)],
            ..Store::default()
        };
        let mut input = error();
        input.card_network = Some("test".into());
        input.issuer_error_code = Some(input_code.into());
        assert_eq!(
            lookup_from_error_info(&store, &input).unwrap().decision,
            "retry"
        );
    }
}

#[test]
fn every_key_component_is_exact_and_case_sensitive() {
    let store = Store {
        rules: vec![rule("C1", "connector message", GsmDecision::Retry)],
        ..Store::default()
    };
    for index in 0..5 {
        let mut input = error();
        match index {
            0 => input.connector = "Synthetic".into(),
            1 => input.flow = "Authorize".into(),
            2 => input.sub_flow = "Test".into(),
            3 => input.error_code = Some("c1".into()),
            _ => input.error_message = Some("Connector message".into()),
        }
        assert!(get_gsm_rule(&store, &input).is_none());
    }
    assert!(get_gsm_rule(&store, &error()).is_some());
}

#[test]
fn absent_connector_fields_match_empty_strings_and_a_miss_stays_none() {
    let mut input = error();
    input.error_code = None;
    input.error_message = None;
    let store = Store {
        rules: vec![rule("", "", GsmDecision::DoDefault)],
        ..Store::default()
    };
    assert_eq!(
        lookup_from_error_info(&store, &input).unwrap().decision,
        "do_default"
    );
    assert!(lookup_from_error_info(&Store::default(), &input).is_none());
}

#[test]
fn every_response_flag_and_detail_survives_lookup() {
    let mut value = rule("C1", "connector message", GsmDecision::Retry);
    value.step_up_possible = true;
    value.clear_pan_possible = true;
    value.alternate_network_possible = true;
    value.unified_code = Some("unified".into());
    value.unified_message = Some("message".into());
    value.error_category = Some("category".into());
    value.standardised_code = Some("standard".into());
    value.description = Some("description".into());
    value.user_guidance_message = Some("guidance".into());
    let store = Store {
        rules: vec![value],
        ..Store::default()
    };
    let output = serde_json::to_value(lookup_from_error_info(&store, &error()).unwrap()).unwrap();
    assert_eq!(
        output,
        serde_json::json!({"decision":"retry", "stepUpPossible":true, "clearPanPossible":true, "alternateNetworkPossible":true, "unifiedCode":"unified", "unifiedMessage":"message", "errorCategory":"category", "standardisedCode":"standard", "description":"description", "userGuidanceMessage":"guidance"})
    );
}

#[test]
fn input_wire_defaults_and_decision_spelling_remain_strict() {
    let input: GsmErrorInfo =
        serde_json::from_str(r#"{"connector":"synthetic","errorCode":"C1"}"#).unwrap();
    assert_eq!(
        (&input.flow, &input.sub_flow),
        (&String::new(), &String::new())
    );
    assert_eq!(input.error_code.as_deref(), Some("C1"));
    assert_eq!("retry".parse::<GsmDecision>().unwrap().to_string(), "retry");
    assert_eq!(
        "do_default".parse::<GsmDecision>().unwrap().to_string(),
        "do_default"
    );
    assert!("Retry".parse::<GsmDecision>().is_err());
    assert!("unknown".parse::<GsmDecision>().is_err());
}

#[tokio::test]
async fn routing_preserves_cedar_and_evidence_refusals_before_store_access() {
    for (cedar, empty_evidence) in [
        ("forbid(principal, action, resource);", false),
        ("permit(principal, action, resource);", true),
    ] {
        let engine = PolicyEngine::from_sources(cedar, UNLIMITED_JDM).unwrap();
        let agent = AgentContext::no_budget("synthetic");
        let mut proposal = ActionProposal::zero_cost("gsm-contract");
        if empty_evidence {
            proposal.evidence_ids.clear();
        }
        let store = Store {
            rules: vec![rule("C1", "connector message", GsmDecision::Retry)],
            ..Store::default()
        };
        let refusal = routing::decide(&engine, &agent, &proposal, &store, &error())
            .await
            .unwrap_err();
        assert!(!refusal.allowed);
        assert!(store.calls.borrow().is_empty());
    }
}

#[tokio::test]
async fn permitted_routing_returns_the_lookup_result() {
    let engine =
        PolicyEngine::from_sources("permit(principal, action, resource);", UNLIMITED_JDM).unwrap();
    let agent = AgentContext::no_budget("synthetic");
    let proposal = ActionProposal::zero_cost("gsm-contract");
    let store = Store {
        rules: vec![rule("C1", "connector message", GsmDecision::Retry)],
        ..Store::default()
    };
    let output = routing::decide(&engine, &agent, &proposal, &store, &error())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.decision, "retry");
    assert_eq!(store.calls.borrow().len(), 1);
}

#[tokio::test]
async fn exhausted_budget_refuses_before_lookup_with_the_same_permitted_proposal() {
    let engine = PolicyEngine::from_repo(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut proposal = ActionProposal::zero_cost("research");
    proposal.estimated_cost_worst_case = Dec::from_strict("0.30").unwrap();
    proposal.lower_bound_profit = Dec::from_strict("1.00").unwrap();
    proposal.maximum_loss = Dec::from_strict("1.00").unwrap();
    proposal.worst_case_cash_after = Dec::from_strict("100.00").unwrap();
    proposal.attribution_method = "holdout".into();
    let store = Store {
        rules: vec![rule("C1", "connector message", GsmDecision::Retry)],
        ..Store::default()
    };
    let funded = AgentContext {
        tenant_id: "synthetic".into(),
        earned_budget_available: Dec::from_strict("100.00").unwrap(),
        bootstrap_budget_remaining: Dec::from_strict("100.00").unwrap(),
    };
    assert!(
        routing::decide(&engine, &funded, &proposal, &store, &error())
            .await
            .is_ok()
    );
    store.calls.borrow_mut().clear();
    let exhausted = AgentContext::no_budget("synthetic");
    assert!(
        routing::decide(&engine, &exhausted, &proposal, &store, &error())
            .await
            .is_err()
    );
    assert!(store.calls.borrow().is_empty());
}
