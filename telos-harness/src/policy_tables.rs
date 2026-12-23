//! The policy tables the floors read, and where they came from (Operately T4: the hook is a thin reader).
//!
//! Every floor here judges by DATA: the model pools (R-M), the loop phrases (R-X), the placement map (R-P), the
//! remote-build record (R-C), the destructive-command classes (`auth`) and the rule texts an agent reads. Until
//! now each table was compiled into the binary, so a change to one was a rebuild and a hand install. The tables
//! now live in one process-wide place, [`tables`], and have one of two origins:
//!
//! * [`PolicyOrigin::Deployed`]: the reviewed, signed artefact caretaker applies (`policy/harness-policy.toml`;
//!   `docs/harness-policy/deployed-policy.md` is the contract), read at hook start by the hook's policy reader
//!   and installed here with [`install`]. A refusal names the artefact's digest and the receipt of its apply.
//! * [`PolicyOrigin::Bootstrap`]: no artefact is deployed anywhere on this host, so the compiled-in copies are
//!   what the floors read. This is the bootstrap case only - a host where the deployment has not yet written
//!   anything - and every refusal under it says so, naming the paths that were looked in.
//!
//! A deployment directory that EXISTS but cannot be verified (no pointer, an unsigned record, a copy that is not
//! the signed bytes) is neither: the hook's reader reports it CLOSED and refuses every call the floors judge,
//! naming the cause (and, for a tamper, the byte). Nothing in this module reads the filesystem or the
//! environment: the reader in `telos-hook` does, and installs what it verified.
//!
//! The record: every refusal - the owner floors', the read floors', the destructive half's - is one JSONL line
//! ([`RefusalRecord`]) carrying the rule, the policy in force (digest, receipt id) and the provenance
//! ([`Provenance`]: dispatch, task, lane, host), so the refusals per 100 tool calls can be counted per rule (the M0
//! inventory found only R-X recording) and each one is actionable without trusting the lane's own account.

use std::sync::{Arc, LazyLock, RwLock};

use serde_json::{json, Value};

use crate::auth::BOOTSTRAP_DESTRUCTIVE;
use crate::owner_floor::{
    self, Enforcement, Placement, Pool, RemoteBuild, LOOP_PHRASES, POOLS_POLICY, RULES,
};

/// A rule text as an agent reads it: the id, how it is enforced, and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleText {
    pub id: &'static str,
    pub enforcement: Enforcement,
    pub text: &'static str,
}

/// One destructive-command class (the Rust half of the floor, `auth::destructive`): the programs it names and
/// the argument conditions that make it fire. Every field is optional except `id`; an empty field is no
/// condition. `markers` is the one condition judged on the whole command text (a fork bomb has no command
/// position); everything else is judged on the command position of each segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestructiveClass {
    /// The class as the refusal names it.
    pub id: &'static str,
    /// Any of these anywhere in the command (whitespace removed for the comparison) fires the class.
    pub markers: &'static [&'static str],
    /// The program words (basename) this class names.
    pub programs: &'static [&'static str],
    /// A program beginning with this.
    pub program_prefix: Option<&'static str>,
    /// Fires when ANY argument begins with one of these.
    pub any_argument_prefix: &'static [&'static str],
    /// Fires when ANY argument is one of these (with [`Self::all_arguments`], which must all be present).
    pub any_argument: &'static [&'static str],
    /// Every one of these must be an argument.
    pub all_arguments: &'static [&'static str],
    /// A short flag (not `--`) carrying every one of these letters is a recursive flag.
    pub recursive_short_cluster_letters: &'static [&'static str],
    /// Long flags that mean recursive or force.
    pub recursive_long_flags: &'static [&'static str],
    /// The targets that are a root: matched literally (an empty target, `~`, `$HOME`, `*`); an absolute path of
    /// depth one or less is a root by construction, whichever the table lists.
    pub root_targets: &'static [&'static str],
    /// The redirection words this class judges.
    pub redirects: &'static [&'static str],
    /// A redirection target beginning with one of these.
    pub target_prefixes: &'static [&'static str],
}

impl DestructiveClass {
    /// A class with every condition empty.
    pub const fn empty(id: &'static str) -> Self {
        Self {
            id,
            markers: &[],
            programs: &[],
            program_prefix: None,
            any_argument_prefix: &[],
            any_argument: &[],
            all_arguments: &[],
            recursive_short_cluster_letters: &[],
            recursive_long_flags: &[],
            root_targets: &[],
            redirects: &[],
            target_prefixes: &[],
        }
    }
}

/// The deployed artefact a hook verified and installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployed {
    /// `sha256:<64 hex>` of the artefact's exact bytes.
    pub digest: String,
    /// The receipt of the apply (`polrec_…`), from the deployment's pointer.
    pub receipt_id: String,
    /// `sha256:<64 hex>` of the signed `applied` record line.
    pub record_digest: String,
    /// The key that signed it (`ed25519:…`).
    pub signed_by: String,
    /// When it was applied (RFC 3339).
    pub applied_at: String,
    /// The deployment directory it was read from.
    pub path: String,
    /// The artefact's vocabulary: `documentation` or `private`.
    pub vocabulary: String,
}

/// Where the tables in force came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyOrigin {
    /// No deployed artefact anywhere: the compiled-in tables. The bootstrap case, named in every refusal, with
    /// every path the reader looked in.
    Bootstrap {
        looked: Vec<String>,
    },
    Deployed(Deployed),
}

impl PolicyOrigin {
    pub fn deployed(&self) -> Option<&Deployed> {
        match self {
            PolicyOrigin::Deployed(d) => Some(d),
            PolicyOrigin::Bootstrap { .. } => None,
        }
    }

    /// One line for a refusal: what policy is in force and where it came from.
    pub fn in_force(&self) -> String {
        match self {
            PolicyOrigin::Deployed(d) => format!(
                "[policy in force: the deployed artefact {} (receipt {}, applied {}, signed by {}), read from {}]",
                d.digest, d.receipt_id, d.applied_at, d.signed_by, d.path
            ),
            PolicyOrigin::Bootstrap { looked } => format!(
                "[policy in force: the compiled-in bootstrap tables; no deployed policy was found at {}]",
                if looked.is_empty() { "(no deployment path was looked in)".to_owned() } else { looked.join(" or ") }
            ),
        }
    }

    /// The policy as a record names it.
    pub fn record(&self) -> Value {
        match self {
            PolicyOrigin::Deployed(d) => json!({
                "source": "deployed",
                "digest": d.digest,
                "receipt_id": d.receipt_id,
                "record_digest": d.record_digest,
                "signed_by": d.signed_by,
                "applied_at": d.applied_at,
                "path": d.path,
                "vocabulary": d.vocabulary,
            }),
            PolicyOrigin::Bootstrap { looked } => json!({
                "source": "bootstrap",
                "digest": Value::Null,
                "receipt_id": Value::Null,
                "looked": looked,
            }),
        }
    }
}

/// The tables every floor reads, and where they came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyTables {
    pub origin: PolicyOrigin,
    /// The provider-wide pool entries (R-M): `name` is the provider.
    pub pools: Vec<Pool>,
    /// The per-model entries (R-M): `name` is the model id.
    pub models: Vec<Pool>,
    /// Providers refused absolutely (R-M); the pool table cannot un-ban them.
    pub absolute_bans: Vec<String>,
    /// The loop phrases (R-X): a closed list; `until` alone is never judged.
    pub loop_phrases: Vec<String>,
    /// The rule texts an agent reads, in the order the artefact carries them.
    pub rules: Vec<RuleText>,
    /// The placement map R-P judges against. `None` under the bootstrap origin: the hook resolves it from the
    /// host paths (the hand-placed file) or the compiled-in documentation map.
    pub placement: Option<Placement>,
    /// The remote-build record R-C judges against. `None` under the bootstrap origin: the host paths.
    pub remote_build: Option<RemoteBuild>,
    /// The destructive-command classes, in the order the table lists them.
    pub destructive: Vec<DestructiveClass>,
}

impl PolicyTables {
    /// The compiled-in tables: what every floor read before a policy was deployed, with the origin saying so.
    pub fn bootstrap(looked: Vec<String>) -> Self {
        let (pools, models) = owner_floor::parse_pools(POOLS_POLICY);
        Self {
            origin: PolicyOrigin::Bootstrap { looked },
            pools,
            models,
            absolute_bans: owner_floor::BANNED_POOLS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            loop_phrases: LOOP_PHRASES.iter().map(|s| (*s).to_owned()).collect(),
            rules: RULES
                .iter()
                .map(|(id, enforcement, text)| RuleText {
                    id,
                    enforcement: *enforcement,
                    text,
                })
                .collect(),
            placement: None,
            remote_build: None,
            destructive: BOOTSTRAP_DESTRUCTIVE.to_vec(),
        }
    }

    /// Where the model policy an agent reads is named: the policy file under the bootstrap origin, the deployed
    /// artefact's digest otherwise.
    pub fn pools_label(&self) -> String {
        match &self.origin {
            PolicyOrigin::Deployed(d) => format!("the deployed policy {}", d.digest),
            PolicyOrigin::Bootstrap { .. } => owner_floor::POLICY_FILE.to_owned(),
        }
    }

    /// How a pool's state is changed under this origin: the sentence an unlisted-model refusal carries.
    pub fn pools_change_route(&self) -> &'static str {
        match &self.origin {
            PolicyOrigin::Deployed(_) => {
                "a reviewed pull request on policy/harness-policy.toml in caretaker, then `caretakerctl policy sign` and `policy apply`, deployed to this host"
            }
            PolicyOrigin::Bootstrap { .. } => "a commit to the policy (and a rebuild of the hook from main)",
        }
    }

    /// The rule texts by id, enforcement and text, as [`owner_floor::constraints`] consumes them.
    pub fn rules(&self) -> Vec<(&'static str, Enforcement, &'static str)> {
        self.rules
            .iter()
            .map(|r| (r.id, r.enforcement, r.text))
            .collect()
    }
}

static TABLES: LazyLock<RwLock<Arc<PolicyTables>>> =
    LazyLock::new(|| RwLock::new(Arc::new(PolicyTables::bootstrap(Vec::new()))));

thread_local! {
    /// A thread's own tables, while a test runs [`with_tables`]. Tests in one binary share the process, so a test
    /// that wants other tables scopes them to its own thread and never touches what the others read.
    static SCOPED: std::cell::RefCell<Option<Arc<PolicyTables>>> = const { std::cell::RefCell::new(None) };
}

/// The tables in force on this thread: a test's scoped ones, else the installed ones, else the compiled-in
/// bootstrap tables.
pub fn tables() -> Arc<PolicyTables> {
    if let Some(t) = SCOPED.with(|s| s.borrow().clone()) {
        return t;
    }
    TABLES.read().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Install the tables a verified deployment yielded (or the bootstrap tables, with the paths that were looked
/// in). The hook's reader calls this once at start; the floors read [`tables`] for the rest of the process.
pub fn install(tables: PolicyTables) {
    *TABLES.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(tables);
}

/// Run `f` with `tables` in force on this thread, then restore what the thread read before. The scoping a test
/// uses; the hook uses [`install`].
pub fn with_tables<R>(tables: PolicyTables, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<Arc<PolicyTables>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            SCOPED.with(|s| *s.borrow_mut() = self.0.take());
        }
    }
    let previous = SCOPED.with(|s| s.borrow_mut().replace(Arc::new(tables)));
    let _reset = Reset(previous);
    f()
}

/// Who was refused and where: the dispatch id, the task id, the lane id and the host the refusal happened on.
///
/// Every record carries all four (item 824 S2). Each is a fact the harness established, never a value the caller
/// passes: the host is read from `/etc/hostname`, the task from the hook's own session binding, and a field no
/// harness-side fact establishes today is the literal [`UNKNOWN`] rather than a caller-claimed id (the dispatch
/// and the lane identity are known only to the launcher that exports them; item 824 S3 issues the principal that
/// will establish them). A record that says `lane: unknown` is honest; one that names a forged lane is not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    /// The orchestration dispatch (`ctx_...`) the refusal happened under, or [`UNKNOWN`].
    pub dispatch: String,
    /// The Operately task id, from the hook's own binding record, or [`UNKNOWN`].
    pub task: String,
    /// The lane identity, when a harness-side fact establishes one, or [`UNKNOWN`].
    pub lane: String,
    /// This machine's hostname, read from `/etc/hostname` - never an environment variable a lane can set.
    pub host: String,
}

/// The marker for a provenance field the harness cannot establish from its own facts. Never a caller's value.
pub const UNKNOWN: &str = "unknown";

impl Provenance {
    /// A principal is a lane when it carries a lane identity: a lane id or a dispatch id. This classifies what a
    /// caller CLAIMS about itself and grants nothing - item 824 S2 hands the record's path to no caller, so there is
    /// no owner exemption to wear, and a process that clears both variables is not thereby the owner. Item 824 S3
    /// replaces the claim with a principal the harness verifies.
    pub fn is_lane(&self) -> bool {
        !self.lane.is_empty() || !self.dispatch.is_empty()
    }
}

/// One refusal record: the JSONL line the hook appends for every refusal, whatever the floor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusalRecord {
    pub rule: String,
    /// The bracketed tag the refusal carried (`[owner-floor R-M]`, `[secrets-floor]`), so counts are per floor.
    pub tag: String,
    /// The class within the floor (a read floor's `secret-path`, the destructive half's class id).
    pub class: Option<String>,
    /// The R-X audit event, when the refusal is one (`unbounded_loop_refused`, `rounds_exhausted`).
    pub event: Option<String>,
    pub loop_phrase: Option<String>,
    pub rounds: Option<u32>,
    /// The runtime's tool name.
    pub tool: String,
    /// The dispatch, task, lane and host the refusal belongs to.
    pub provenance: Provenance,
    /// For a refused audit-path redirect: the path the caller tried to point the record at.
    pub attempted: Option<String>,
    pub policy: Value,
}

impl RefusalRecord {
    /// The one JSONL line. It carries no message and no path of the refused call: a refusal's text is for the
    /// agent, and the sweep that counts refusals needs the rule, the class and the policy, never the content. The
    /// provenance is not content - it is who and where, each field harness-established or [`UNKNOWN`] - and
    /// `attempted` is the caller's own chosen path, the one path a record may name because the evidence that a
    /// redirect was attempted is useless without it.
    pub fn jsonl(&self, now: i64) -> String {
        let mut v = json!({
            "ts": now,
            "rule": self.rule,
            "tag": self.tag,
            "class": self.class,
            "tool": self.tool,
            "dispatch": self.provenance.dispatch,
            "task": self.provenance.task,
            // `item` is the historical name for the task id; kept so existing readers keep working.
            "item": self.provenance.task,
            "lane": self.provenance.lane,
            "host": self.provenance.host,
            "policy": self.policy,
        });
        if let Some(attempted) = &self.attempted {
            v["attempted"] = json!(attempted);
        }
        if let Some(event) = &self.event {
            v["event"] = json!(event);
            v["loop"] = json!(self.loop_phrase);
            v["rounds"] = json!(self.rounds);
        }
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bootstrap_tables_are_the_compiled_in_ones_and_say_so() {
        let t = PolicyTables::bootstrap(vec!["/a".into(), "/b".into()]);
        assert!(matches!(t.origin, PolicyOrigin::Bootstrap { .. }));
        assert_eq!(t.absolute_bans, vec!["kimi-coding", "kimi", "moonshotai"]);
        assert_eq!(t.loop_phrases.len(), LOOP_PHRASES.len());
        assert_eq!(t.rules.len(), RULES.len());
        assert!(t
            .pools
            .iter()
            .any(|p| p.name == "anthropic" && p.state == "exhausted"));
        assert!(t
            .models
            .iter()
            .any(|m| m.name == "zai/glm-5.4" && m.state == "allowed"));
        assert!(t.placement.is_none() && t.remote_build.is_none());
        assert_eq!(t.destructive.len(), BOOTSTRAP_DESTRUCTIVE.len());
        let line = t.origin.in_force();
        assert!(line.contains("compiled-in bootstrap tables"), "{line}");
        assert!(line.contains("/a or /b"), "{line}");
        assert!(
            line.starts_with("[policy in force:") && line.ends_with(']'),
            "{line}"
        );
    }

    #[test]
    fn a_deployed_origin_names_the_digest_and_the_receipt() {
        let t = PolicyTables {
            origin: PolicyOrigin::Deployed(Deployed {
                digest: "sha256:ab".into(),
                receipt_id: "polrec_01J".into(),
                record_digest: "sha256:cd".into(),
                signed_by: "ed25519:1".into(),
                applied_at: "2026-12-17T00:00:00Z".into(),
                path: "/deploy".into(),
                vocabulary: "documentation".into(),
            }),
            ..PolicyTables::bootstrap(Vec::new())
        };
        let line = t.origin.in_force();
        assert!(
            line.contains("deployed artefact sha256:ab (receipt polrec_01J"),
            "{line}"
        );
        assert_eq!(t.pools_label(), "the deployed policy sha256:ab");
        assert!(t.pools_change_route().contains("caretakerctl policy sign"));
        let r = t.origin.record();
        assert_eq!(r["source"], "deployed");
        assert_eq!(r["receipt_id"], "polrec_01J");
    }

    #[test]
    fn install_replaces_the_origin_for_the_process_and_with_tables_scopes_a_thread() {
        // The tests share one process, so what is installed differs only in the origin, never in a table.
        install(PolicyTables::bootstrap(vec!["/looked".into()]));
        assert!(tables().origin.in_force().contains("/looked"));
        let scoped = PolicyTables {
            loop_phrases: vec!["until blue".into()],
            ..PolicyTables::bootstrap(Vec::new())
        };
        // The bootstrap list's own phrases are built at run time, so this source never quotes one.
        let listed = format!("{} x", LOOP_PHRASES[21]);
        assert!(
            !owner_floor::loop_phrases(&listed).is_empty(),
            "the bootstrap list finds its own phrase"
        );
        with_tables(scoped, || {
            assert_eq!(tables().loop_phrases, vec!["until blue".to_string()]);
            assert!(tables().origin.in_force().contains("no deployment path"));
            let finding = owner_floor::loop_phrases("polish until blue, then stop")
                .pop()
                .unwrap();
            assert_eq!(finding.phrase, "until blue");
            assert!(
                owner_floor::loop_phrases(&listed).is_empty(),
                "the scoped table replaced the list"
            );
            // A bound followed by a scoped phrase does not bound that later loop.
            assert!(!owner_floor::line_has_round_bound(
                "max_rounds: 3 then until blue"
            ));
        });
        assert_eq!(tables().loop_phrases.len(), LOOP_PHRASES.len());
        assert_eq!(owner_floor::loop_phrases(&listed).len(), 1);
        install(PolicyTables::bootstrap(Vec::new()));
    }

    #[test]
    fn the_rule_texts_come_from_the_tables_in_force() {
        let text: &'static str = Box::leak("a deployed R-B text".to_string().into_boxed_str());
        let scoped = PolicyTables {
            rules: vec![RuleText {
                id: "R-B",
                enforcement: Enforcement::Advisory,
                text,
            }],
            ..PolicyTables::bootstrap(Vec::new())
        };
        with_tables(scoped, || {
            let c = owner_floor::constraints();
            assert_eq!(c.len(), 1);
            assert_eq!(c[0].id, "R-B");
            assert_eq!(c[0].rank, 1);
            assert!(
                c[0].text.starts_with("a deployed R-B text"),
                "{}",
                c[0].text
            );
            assert!(c[0].check.is_none());
        });
        assert_eq!(owner_floor::constraints().len(), RULES.len());
    }

    #[test]
    fn a_refusal_names_the_policy_in_force() {
        let scoped = PolicyTables {
            origin: PolicyOrigin::Deployed(Deployed {
                digest: "sha256:ab".into(),
                receipt_id: "polrec_01J".into(),
                record_digest: "sha256:cd".into(),
                signed_by: "ed25519:1".into(),
                applied_at: "2026-12-17T00:00:00Z".into(),
                path: "/deploy".into(),
                vocabulary: "documentation".into(),
            }),
            ..PolicyTables::bootstrap(Vec::new())
        };
        with_tables(scoped, || {
            let r = owner_floor::check(
                "Bash",
                &serde_json::json!({"command": "pi --model kimi/k2"}),
                &owner_floor::Host::default(),
            )
            .unwrap_err();
            assert_eq!(r.rule, "R-M");
            assert!(
                r.message.contains(
                    "[policy in force: the deployed artefact sha256:ab (receipt polrec_01J"
                ),
                "{}",
                r.message
            );
        });
        let r = owner_floor::check(
            "Bash",
            &serde_json::json!({"command": "pi --model kimi/k2"}),
            &owner_floor::Host::default(),
        )
        .unwrap_err();
        assert!(
            r.message.contains("compiled-in bootstrap tables"),
            "{}",
            r.message
        );
    }

    #[test]
    fn a_lane_is_a_claimed_identity_that_grants_nothing() {
        let p = |dispatch: &str, lane: &str| Provenance {
            dispatch: dispatch.into(),
            task: "item-9".into(),
            lane: lane.into(),
            host: "h".into(),
        };
        assert!(p("ctx_1", "").is_lane(), "a dispatch alone marks a lane");
        assert!(p("", "lane-1").is_lane(), "a lane id alone marks a lane");
        assert!(
            !p("", "").is_lane(),
            "no lane identity is not an owner identity"
        );
    }

    #[test]
    fn a_record_carries_the_rule_the_tag_and_the_policy_never_a_message() {
        let r = RefusalRecord {
            rule: "R-M".into(),
            tag: "[owner-floor R-M]".into(),
            class: None,
            event: None,
            loop_phrase: None,
            rounds: None,
            tool: "bash".into(),
            provenance: Provenance {
                dispatch: "ctx_synthetic_9".into(),
                task: "item-9".into(),
                lane: "lane-1".into(),
                host: "build-host.example".into(),
            },
            attempted: None,
            policy: PolicyOrigin::Bootstrap {
                looked: vec!["/x".into()],
            }
            .record(),
        };
        let line = r.jsonl(7);
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["ts"], 7);
        assert_eq!(v["rule"], "R-M");
        assert_eq!(v["tag"], "[owner-floor R-M]");
        assert_eq!(v["tool"], "bash");
        assert_eq!(v["dispatch"], "ctx_synthetic_9");
        assert_eq!(v["task"], "item-9");
        assert_eq!(v["item"], "item-9");
        assert_eq!(v["lane"], "lane-1");
        assert_eq!(v["host"], "build-host.example");
        assert_eq!(v["policy"]["source"], "bootstrap");
        assert!(v.get("event").is_none(), "{line}");
        assert!(v.get("attempted").is_none(), "{line}");
        assert!(!line.contains("message"));
        let r = RefusalRecord {
            event: Some("unbounded_loop_refused".into()),
            loop_phrase: Some("until blue".into()),
            ..r
        };
        let v: Value = serde_json::from_str(&r.jsonl(8)).unwrap();
        assert_eq!(v["event"], "unbounded_loop_refused");
        assert_eq!(v["loop"], "until blue");
        assert_eq!(v["rounds"], Value::Null);
    }
}
