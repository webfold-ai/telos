//! The per-agent MCP tool profiles as Cedar (Orca item
//! orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR, row 1 of
//! docs/0sec-strix-port.md).
//!
//! Four classes, the lane's done-means:
//! * POSITIVE — a granted tool passes for the profile that carries it;
//! * NEGATIVE — a profile with fewer grants refuses the ungranted tool;
//! * LOAD REFUSAL — an unknown profile or tool is refused (default deny), and
//!   a policy naming a tool or profile the pinned file does not know fails
//!   validation (mutation control included);
//! * DRIFT — the committed Cedar set matches the pinned copy of 0security's
//!   config/agent-profiles.v1.json in both directions, and the pinned
//!   approval rows carry the deny-on-timeout rule stated once in Telos.
//!   Since slice P2 the fixture IS the consumer's GENERATED file (0security
//!   renders it from a byte-identical copy of the Cedar set), so the drift
//!   test's role is "the consumer was regenerated".

use std::collections::{BTreeMap, BTreeSet};

use telos_policy::{AgentProfileGate, AGENT_PROFILES_CEDAR, PROFILE_NAMES};

const FIXTURE: &str = include_str!("fixtures/agent-profiles.v1.json");

fn gate() -> AgentProfileGate {
    AgentProfileGate::embedded().expect("the committed profile policy parses")
}

fn fixture_grant_list(grants: &[serde_json::Value], where_: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for grant in grants {
        let server = grant["server"].as_str().expect("grant server");
        let tools = grant
            .get("tools")
            .and_then(|t| t.as_array())
            .unwrap_or_else(|| panic!("{where_}: a server-wide grant cannot be a Cedar list"));
        for tool in tools {
            out.push((
                server.to_string(),
                tool.as_str().expect("tool name").to_string(),
            ));
        }
    }
    out
}

/// The fixture's grants as `profile -> {"server.tool"}`: the generated shape
/// (direct `mcp.grants` on each row) and the older `groups` form both expand.
fn fixture_grants(fx: &serde_json::Value) -> BTreeMap<String, BTreeSet<String>> {
    let mut group_map: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    if let Some(groups) = fx["groups"].as_object() {
        for (name, grants) in groups {
            group_map.insert(
                name.as_str(),
                fixture_grant_list(grants.as_array().expect("grant array"), name),
            );
        }
    }
    let mut out = BTreeMap::new();
    let agents = fx["profiles"]["console"]["agents"]
        .as_object()
        .expect("fixture agent rows");
    for (name, row) in agents {
        let where_ = format!("profile {name}");
        let mut list: Vec<(String, String)> = Vec::new();
        if let Some(grouped) = row["mcp"]["groups"].as_array() {
            for g in grouped {
                let gname = g.as_str().expect("group name");
                list.extend(
                    group_map
                        .get(gname)
                        .unwrap_or_else(|| panic!("{where_} names unknown group {gname}"))
                        .clone(),
                );
            }
        }
        if let Some(direct) = row["mcp"]["grants"].as_array() {
            list.extend(fixture_grant_list(direct, &where_));
        }
        out.insert(
            name.clone(),
            list.into_iter().map(|(s, t)| format!("{s}.{t}")).collect(),
        );
    }
    out
}

/// The Cedar text's grants as `profile -> {"server.tool"}`, one permit per
/// profile. A block that does not match the generated shape is an error: the
/// policy of record must stay mechanically comparable to the fixture.
fn cedar_grants(cedar: &str) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut out = BTreeMap::new();
    for block in cedar.split("permit (").skip(1) {
        let principal = block
            .split_once("principal == Margin::Agent::\"agent-")
            .map(|(_, rest)| rest)
            .ok_or("a permit without a profile principal")?;
        let name = principal
            .split('"')
            .next()
            .ok_or("an unterminated principal id")?
            .to_string();
        let marker = "].contains(resource.name)";
        let list = if let Some((_, rest)) = block.split_once("resource.name in [") {
            // The `in` form (Cedar refuses it for set membership; kept here so
            // a legacy edit fails the extraction loudly, never silently).
            &rest[..rest.find(']').ok_or("an unterminated tool list")?]
        } else if let Some(idx) = block.find(marker) {
            // The generated form: `[ ... ].contains(resource.name)`.
            let head = &block[..idx];
            let open = head
                .rfind('[')
                .ok_or("a tool list without an opening bracket")?;
            &head[open + 1..]
        } else {
            return Err("a profile permit without a tool list".to_string());
        };
        if out.contains_key(&name) {
            return Err(format!("a second permit for the {name} profile"));
        }
        let mut set = BTreeSet::new();
        for item in list.split(',') {
            let item = item.trim().trim_end_matches(',');
            if item.is_empty() {
                continue;
            }
            let tool = item
                .strip_prefix("\"mcp.tool.")
                .and_then(|t| t.strip_suffix('"'))
                .ok_or_else(|| format!("a non-resource entry in the {name} tool list: {item}"))?;
            if !set.insert(tool.to_string()) {
                return Err(format!("a duplicate entry in the {name} tool list: {tool}"));
            }
        }
        if set.is_empty() {
            return Err(format!("the {name} profile grants nothing"));
        }
        out.insert(name, set);
    }
    Ok(out)
}

fn assert_no_drift(cedar: &str, fx: &serde_json::Value) {
    let mut policy = cedar_grants(cedar).expect("the Cedar policy is mechanically comparable");
    let fixture = fixture_grants(fx);
    // The forbid block is not a grant: the destructive memory tool appears in
    // no profile's fixture row either, so the comparison stays exact.
    policy.retain(|name, _| name != "agent-memory_forbid");
    assert_eq!(
        policy.len(),
        fixture.len(),
        "the policy and the fixture disagree on the profile rows"
    );
    for (name, tools) in &fixture {
        let got = policy
            .get(name)
            .unwrap_or_else(|| panic!("profile {name} is in the fixture but not the policy"));
        let missing_in_policy: Vec<_> = tools.difference(got).collect();
        let missing_in_fixture: Vec<_> = got.difference(tools).collect();
        assert!(
            missing_in_policy.is_empty(),
            "profile {name}: granted in the fixture but not the policy: {missing_in_policy:?}"
        );
        assert!(
            missing_in_fixture.is_empty(),
            "profile {name}: granted in the policy but not the fixture: {missing_in_fixture:?}"
        );
    }
}

#[test]
fn every_profile_loads_and_grants_its_row_tools() {
    let g = gate();
    // One granted tool per surface the profile's row carries.
    let probes: [(&str, &[(&str, &str)]); 6] = [
        (
            "console",
            &[
                ("nexus", "list_tasks"),
                ("operately", "get_space"),
                ("telos-bridge", "memory_record"),
                ("netbird", "list_peers"),
                ("pangolin", "pangolin_orgs"),
            ],
        ),
        (
            "code",
            &[("nexus", "list_tasks"), ("operately", "get_space")],
        ),
        (
            "security",
            &[("netbird", "list_peers"), ("telos-bridge", "policy_check")],
        ),
        ("discovery", &[("pangolin", "pangolin_orgs")]),
        (
            "verify",
            &[("operately", "get_space"), ("telos-bridge", "receipt_list")],
        ),
        (
            "report",
            &[
                ("operately", "create_task"),
                ("telos-bridge", "receipt_list"),
            ],
        ),
    ];
    for (profile, tools) in probes {
        for (server, tool) in tools {
            let d = g.authorize(profile, server, tool);
            assert!(
                d.allowed,
                "{profile} must grant {server}.{tool}: {} ({:?})",
                d.reason, d.layer
            );
        }
    }
}

#[test]
fn a_profile_with_fewer_grants_refuses_the_ungranted_tool() {
    let g = gate();
    // Every profile except the console row lacks something another row has;
    // the console row is the union, so its negative is the forbidden tool.
    let negatives: [(&str, &[(&str, &str)]); 6] = [
        ("console", &[("telos-bridge", "memory_forget")]),
        (
            "code",
            &[
                ("operately", "create_task"),
                ("netbird", "list_peers"),
                ("telos-bridge", "memory_recall"),
            ],
        ),
        (
            "security",
            &[("nexus", "list_tasks"), ("operately", "create_task")],
        ),
        (
            "discovery",
            &[("operately", "get_space"), ("telos-bridge", "policy_check")],
        ),
        (
            "verify",
            &[("nexus", "list_tasks"), ("netbird", "list_peers")],
        ),
        (
            "report",
            &[("netbird", "list_peers"), ("telos-bridge", "memory_record")],
        ),
    ];
    for (profile, tools) in negatives {
        for (server, tool) in tools {
            let d = g.authorize(profile, server, tool);
            assert!(
                !d.allowed,
                "{profile} must NOT grant {server}.{tool}: {}",
                d.reason
            );
        }
    }
}

#[test]
fn an_unknown_profile_is_refused() {
    let g = gate();
    for profile in ["ghost", "", "Console", "agent-console"] {
        let d = g.authorize(profile, "nexus", "list_tasks");
        assert!(
            !d.allowed,
            "profile {profile:?} is not a fixture row and must be refused: {}",
            d.reason
        );
    }
}

#[test]
fn an_unknown_server_or_tool_is_refused() {
    let g = gate();
    for (server, tool) in [
        ("nexus", "delete_everything"),
        ("not-a-server", "list_tasks"),
        ("telos-bridge", "memory_forget"),
    ] {
        let d = g.authorize("console", server, tool);
        assert!(
            !d.allowed,
            "console must not grant {server}.{tool}: {}",
            d.reason
        );
    }
}

#[test]
fn the_policy_matches_the_pinned_profile_file() {
    let fx: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the pinned 0sec profile file parses");
    assert_no_drift(AGENT_PROFILES_CEDAR, &fx);
}

#[test]
fn a_tool_added_to_the_policy_without_the_fixture_fails_validation() {
    let fx: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the pinned 0sec profile file parses");
    // Mutation control for the load-refusal class: widen the code profile by
    // one tool and the validator must refuse the set. The target is the code
    // list's last entry (no trailing comma), so exactly one list widens.
    let mutated = AGENT_PROFILES_CEDAR.replace(
        "    \"mcp.tool.operately.list_project_template_comments\"\n",
        "    \"mcp.tool.operately.list_project_template_comments\",\n    \"mcp.tool.nexus.delete_task\"\n",
    );
    assert!(
        mutated != AGENT_PROFILES_CEDAR,
        "the mutation target must exist"
    );
    let policy = cedar_grants(&mutated).expect("the mutated policy is still comparable");
    let fixture = fixture_grants(&fx);
    let widened = policy.get("code").expect("code row");
    assert!(
        widened.contains("nexus.delete_task") && !fixture["code"].contains("nexus.delete_task"),
        "the mutation must widen the policy beyond the fixture"
    );
    let drifted = policy
        .iter()
        .any(|(name, tools)| fixture.get(name).map(|f| f != tools).unwrap_or(true));
    assert!(drifted, "the widened set must fail the drift comparison");
}

#[test]
fn a_grant_in_the_fixture_without_the_policy_fails_validation() {
    let fx: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the pinned 0sec profile file parses");
    // Mutation control the other way: widen the fixture and the policy set is
    // now too narrow — the drift comparison must refuse it. The generated
    // fixture carries direct grants: the code row's nexus grant is the target.
    let mut widened = fx.clone();
    let nexus = widened["profiles"]["console"]["agents"]["code"]["mcp"]["grants"]
        .as_array_mut()
        .expect("code grants")
        .iter_mut()
        .find(|grant| grant["server"] == "nexus")
        .expect("the code row grants nexus");
    nexus["tools"]
        .as_array_mut()
        .expect("nexus tools")
        .push(serde_json::Value::String("delete_task".into()));
    let policy = cedar_grants(AGENT_PROFILES_CEDAR).expect("the committed policy is comparable");
    let fixture = fixture_grants(&widened);
    let missing: Vec<_> = fixture["code"]
        .difference(policy.get("code").expect("code row"))
        .collect();
    assert_eq!(missing, ["nexus.delete_task"]);
}

#[test]
fn the_pinned_fixture_is_the_consumer_s_generated_file() {
    // Since P2 the fixture is 0security's RENDERED file, not a hand-written one:
    // one profile, no `groups` section, one direct grant per server on every row,
    // the description naming its source, and the approval row of rule 4. A
    // hand-edited fixture in the old shape fails here even if its grants agree.
    let fx: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the pinned 0sec profile file parses");
    assert!(
        fx.get("groups").is_none(),
        "the generated file carries no groups section"
    );
    let profiles = fx["profiles"].as_object().expect("profiles");
    assert_eq!(profiles.len(), 1, "one deployment profile");
    let console = &fx["profiles"]["console"];
    assert!(
        console["description"]
            .as_str()
            .unwrap_or_default()
            .contains("config/telos/agent_profiles.cedar"),
        "the description names the Cedar copy the file was rendered from"
    );
    let agents = console["agents"].as_object().expect("agent rows");
    assert_eq!(agents.len(), PROFILE_NAMES.len());
    for (name, row) in agents {
        assert!(
            row["mcp"].get("groups").is_none(),
            "{name}: direct grants only"
        );
        let grants = row["mcp"]["grants"].as_array().expect("direct grants");
        let mut servers: Vec<&str> = Vec::new();
        for grant in grants {
            let server = grant["server"].as_str().expect("grant server");
            assert!(
                !servers.contains(&server),
                "{name}: one grant per server ({server} twice)"
            );
            servers.push(server);
            assert!(
                grant["tools"].as_array().is_some_and(|t| !t.is_empty()),
                "{name}: every grant names tools"
            );
        }
        assert_eq!(row["approval"]["policy"], "ask", "{name}: rule 4");
        assert_eq!(row["approval"]["timeoutSeconds"], 300, "{name}: rule 4");
    }
}

#[test]
fn the_pinned_approval_rows_carry_the_deny_on_timeout_rule() {
    // The rule is stated once, in Telos (docs/0sec-strix-port.md, rule 2, with
    // the primitive at telos-agent/src/host/operator_channel.rs); the 0sec
    // profile rows consume it. The pinned copy proves the consumption: ask on
    // the operator, and the timeout in seconds that ends in a denial.
    let fx: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the pinned 0sec profile file parses");
    let agents = fx["profiles"]["console"]["agents"]
        .as_object()
        .expect("fixture agent rows");
    for name in PROFILE_NAMES {
        let approval = &agents[name]["approval"];
        assert_eq!(
            approval["policy"].as_str().expect("approval policy"),
            "ask",
            "profile {name}: consent asks the operator"
        );
        assert_eq!(
            approval["timeoutSeconds"].as_i64().expect("timeout"),
            300,
            "profile {name}: the timeout that denies is 300s"
        );
    }
}
