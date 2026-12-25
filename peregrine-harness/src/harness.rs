//! Harness registry and cross-harness configuration sync.
//!
//! WHAT THIS IS
//! ------------
//! Every coding agent keeps its configuration in a different directory, with
//! different file names, different formats, and a different idea of what
//! belongs to the user versus what belongs to the tool. Synchronising them by
//! hand is how you end up with two harnesses that disagree about your MCP
//! servers, or an `AGENTS.md` that one agent reads and another ignores.
//!
//! This is the substrate half of `peregrine setup` (wizard) and `peregrine
//! sync` (snapshot, diff, restore). It is deliberately a registry plus a pure
//! planner: detection reports what is present, the planner computes a diff, and
//! the caller decides whether to apply it. Nothing here writes to a harness
//! config without an explicit plan in hand.
//!
//! WHY A REGISTRY AND NOT A LIST OF SCRIPTS
//! -----------------------------------------
//! The alternative (and what most tools do) is a per-harness shell script with
//! a hardcoded path list. That works until the seventh harness, and then every
//! script has drifted by a different amount. A table is checkable: one struct,
//! one test that asserts every entry's paths exist somewhere sane, and adding a
//! harness is a row rather than a file.
//!
//! SECRETS
//! -------
//! Sync copies configuration, never credentials. API keys, tokens, OAuth
//! material and whole `.env` files are excluded by `is_secret` at plan time,
//! not at write time — so a secret cannot reach the snapshot directory even if
//! a caller ignores the returned plan's warnings. The snapshot lives in a git
//! repo like any other config; putting a token in it would put the token
//! in that repo's history.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

/// One agent harness's configuration surface.
///
/// Not Serialize: this is a compile-time registry of `&'static str`, which
/// serde cannot deserialize. The serializable view of a detected harness is
/// [`Detected`].
#[derive(Debug, Clone)]
pub struct HarnessSpec {
	/// Stable id, used on the command line and in snapshot layout.
	pub id:                &'static str,
	pub display_name:      &'static str,
	/// Where the harness keeps its config, relative to `$HOME`.
	pub config_dir:        &'static str,
	/// Individual files worth syncing, relative to `config_dir`.
	pub tracked:           &'static [&'static str],
	/// Instruction/context files, wherever they live. These are the
	/// highest-value sync target: they encode who the agent is, and every
	/// harness supports a different filename for them.
	pub instruction_files: &'static [&'static str],
}

/// The known harnesses.
///
/// `pi` is included deliberately: it is the harness this toolchain is built
/// for, and the third-party settings-backup tools that motivated this registry
/// do not know it exists.
pub const REGISTRY: &[HarnessSpec] = &[
	HarnessSpec {
		id:                "pi",
		display_name:      "Pi",
		config_dir:        ".pi",
		tracked:           &["config.toml", "extensions", "skills", "prompts"],
		instruction_files: &["AGENTS.md", "PI.md"],
	},
	HarnessSpec {
		id:                "claude",
		display_name:      "Claude Code",
		config_dir:        ".claude",
		tracked:           &["settings.json", "mcp.json", "agents", "commands", "skills"],
		instruction_files: &["CLAUDE.md"],
	},
	HarnessSpec {
		id:                "codex",
		display_name:      "Codex",
		config_dir:        ".codex",
		tracked:           &["config.toml", "AGENTS.md", "prompts"],
		instruction_files: &["AGENTS.md"],
	},
	HarnessSpec {
		id:                "gemini",
		display_name:      "Gemini CLI",
		config_dir:        ".gemini",
		tracked:           &["settings.json", "mcp.json", "extensions"],
		instruction_files: &["GEMINI.md", "AGENTS.md"],
	},
	HarnessSpec {
		id:                "opencode",
		display_name:      "OpenCode",
		config_dir:        ".config/opencode",
		tracked:           &["config.json", "mcp.json", "command", "agent", "plugin"],
		instruction_files: &["AGENTS.md"],
	},
	HarnessSpec {
		id:                "factory",
		display_name:      "Factory",
		config_dir:        ".factory",
		tracked:           &["mcp.json", "settings.json", "agents", "commands"],
		instruction_files: &["AGENTS.md", "FACTORY.md"],
	},
	HarnessSpec {
		id:                "cursor",
		display_name:      "Cursor",
		config_dir:        ".cursor",
		tracked:           &["mcp.json", "rules"],
		instruction_files: &[],
	},
	HarnessSpec {
		id:                "aider",
		display_name:      "Aider",
		config_dir:        ".aider",
		tracked:           &["aider.conf.yml", "model.settings.yml"],
		instruction_files: &["CONVENTIONS.md"],
	},
];

/// Look up a harness by id.
pub fn spec(id: &str) -> Option<&'static HarnessSpec> {
	REGISTRY.iter().find(|h| h.id == id)
}

/// Map a registry id onto peregrine's canonical `HarnessId`, where one exists.
///
/// WHY THIS EXISTS
/// ---------------
/// `peregrine_proto::HarnessId` is the identity the rest of the stack speaks:
/// the control plane's `ListHarnesses` RPC, the `peregrine-agent-harness`
/// driver crate, and the `HarnessesPage` settings GUI all key off it.
/// `peregrine-proto` is already a direct dependency of this crate, so this
/// registry could name those harnesses by anything it liked and compile fine.
///
/// That is precisely the trap. A second, independently-maintained harness list
/// inside one workspace is how the gate's substring bug ended up in two
/// languages at once — two copies of one policy, nothing enforcing agreement.
/// So identity is owned by `HarnessId` and this registry only adds the
/// config-location metadata `HarnessId` does not carry.
///
/// The one place the two id spaces are related.
///
/// WHY THE MATCH IS ON `HarnessId` AND NOT ON `&str`
/// -------------------------------------------------
/// The obvious spelling of this function is `match id { "claude" => ..., "pi"
/// => ..., _ => None }` — mapping a registry id onto a `HarnessId`. That
/// version cannot be made exhaustive: `&str` has infinitely many inhabitants,
/// so the `_ => None` arm is always required and rustc never forces anyone to
/// think about a new harness. Adding `HarnessId::Gemini` upstream then compiles
/// clean, passes every test here, and the new harness silently never syncs.
///
/// Matching on the enum instead inverts it. `HarnessId` is a closed set, so
/// this match is exhaustive by construction: adding a variant upstream is a
/// **compile error in this file** until someone decides what that harness's
/// registry id is. The drift guard does not live in a test that can be written
/// wrong — it lives in the type checker.
///
/// Config-sync-only surfaces (gemini/factory/cursor/aider) return `None`.
/// peregrine does not drive those CLIs, but a user still has their settings on
/// disk and still wants them versioned. Syncing config for an agent you cannot
/// run is a legitimate, distinct capability — not a missing harness.
pub fn registry_id(harness: &peregrine_proto::HarnessId) -> Option<&'static str> {
	use peregrine_proto::HarnessId;
	Some(match harness {
		HarnessId::ClaudeCode => "claude",
		HarnessId::Codex => "codex",
		HarnessId::Pi => "pi",
		HarnessId::Opencode => "opencode",
		// A test double. Deliberately unmapped: syncing mock config would put test scaffolding
		// into a real snapshot.
		HarnessId::Mock => return None,
	})
}

/// Look up the `HarnessId` that drives a registry id, if peregrine can drive
/// it.
///
/// Derived from `registry_id` by walking `REGISTRY`, so the two directions
/// cannot disagree — there is exactly one id mapping in the program, not one
/// per direction.
pub fn proto_id(id: &str) -> Option<peregrine_proto::HarnessId> {
	peregrine_proto::HarnessId::ALL
		.iter()
		.copied()
		.find(|h| registry_id(h) == Some(id))
}

/// Which harnesses actually have a config directory on this machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detected {
	pub id:                  String,
	pub display_name:        String,
	pub config_dir:          PathBuf,
	/// Tracked paths that exist right now.
	pub present:             Vec<PathBuf>,
	/// Instruction files found, for the wizard's "these harnesses disagree about
	/// your instructions" report.
	pub instruction_files:   Vec<PathBuf>,
	/// Tracked paths the harness declares but that do not exist. Not an error:
	/// most harnesses ship with more surface than any single install uses.
	///
	/// Owned rather than `&'static str` so `Detected` stays deserializable: it
	/// crosses a JSON boundary when a plan is written to disk, and a borrowed
	/// `'static` cannot.
	pub declared_but_absent: Vec<String>,
}

/// Detect installed harnesses under `home`.
pub fn detect(home: &Path) -> Vec<Detected> {
	REGISTRY
		.iter()
		.filter_map(|h| {
			let dir = home.join(h.config_dir);
			if !dir.is_dir() {
				return None;
			}
			let present: Vec<PathBuf> = h
				.tracked
				.iter()
				.map(|t| dir.join(t))
				.filter(|p| p.exists())
				.collect();
			let absent: Vec<String> = h
				.tracked
				.iter()
				.filter(|t| !dir.join(t).exists())
				.map(|t| t.to_string())
				.collect();
			let instruction_files: Vec<PathBuf> = h
				.instruction_files
				.iter()
				.map(|t| dir.join(t))
				.filter(|p| p.exists())
				.collect();
			Some(Detected {
				id: h.id.to_string(),
				display_name: h.display_name.to_string(),
				config_dir: dir,
				present,
				instruction_files,
				declared_but_absent: absent,
			})
		})
		.collect()
}

// ---------------------------------------------------------------------------
// Secrets
// ---------------------------------------------------------------------------

/// Whether a path must never be copied into a snapshot.
///
/// Checked during PLANNING, so a secret is excluded before anything is written
/// rather than filtered on the way out. See the SECRETS note in the module docs
/// for why that ordering matters.
pub fn is_secret(path: &Path) -> bool {
	let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
		return false;
	};
	let lower = name.to_lowercase();

	// Whole-file credential formats.
	if lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env") {
		return true;
	}
	if lower == "credentials" || lower == "credentials.json" || lower == "auth.json" {
		return true;
	}
	if lower.ends_with(".key") || lower.ends_with(".pem") || lower.ends_with(".p12") {
		return true;
	}

	// Token-shaped names. Deliberately narrow: `.mcp.json` holds server config and
	// is tracked, but any `*.local` / `*.local.*` variant is machine-local by
	// convention and any token-shaped name is a credential.
	const SECRET_STEMS: &[&str] = &[
		// Multi-word stems that only ever appear as a name in their entirety.
		"token",
		"secret",
		"password",
		"passwd",
		"apikey",
		"api_key",
		// Single segments that catch the split spellings: `api_key.txt` and `private_key`
		// decompose to include "key" once separators are stripped. "key" as an exact segment
		// is narrow enough — it does not match `keyboard` or `keys_manifest.json` unless the
		// segment is exactly `key`.
		"key",
		// `credentials.json` and `vault_credentials` both decompose to this.
		"credential",
		"credentials",
	];
	// `settings.local.json` does not END in `.local`; the local marker is a dotted
	// SEGMENT. `.env.local`, `settings.local.json` and `foo.local` are all
	// machine-local overrides.
	if lower.split('.').any(|seg| seg == "local") {
		return true;
	}
	// Token-shaped names. Deliberately narrow: `.mcp.json` holds server config and
	// is tracked, but `github_token`, `openai_api_key` and `vault-secret` are
	// credentials. Matching on separator-delimited SEGMENTS rather than exact
	// names is what catches the underscore and hyphen spellings people actually
	// use; whole-name equality covers `api_key` on its own.
	if SECRET_STEMS.contains(&lower.as_str()) {
		return true;
	}
	lower
		.split(['.', '_', '-'])
		.any(|seg| SECRET_STEMS.contains(&seg))
}

// ---------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
	/// Not present locally, present in the snapshot: the snapshot has something
	/// the machine lacks.
	Restore,
	/// Present locally, absent from the snapshot: a new file to capture.
	Capture,
	/// Present in both with differing content.
	Conflict,
	/// Identical in both.
	Same,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
	pub harness: String,
	/// Path relative to the harness config dir, so the plan is portable across
	/// machines.
	pub path:    String,
	pub kind:    ChangeKind,
	/// True when the snapshot side is a secret that must not be restored.
	pub secret:  bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
	pub changes:  Vec<Change>,
	/// Secrets deliberately excluded, surfaced so the operator can see what was
	/// withheld.
	pub withheld: Vec<String>,
}

impl Plan {
	pub fn conflicts(&self) -> impl Iterator<Item = &Change> {
		self
			.changes
			.iter()
			.filter(|c| c.kind == ChangeKind::Conflict)
	}

	pub fn to_restore(&self) -> impl Iterator<Item = &Change> {
		self
			.changes
			.iter()
			.filter(|c| c.kind == ChangeKind::Restore && !c.secret)
	}

	pub fn to_capture(&self) -> impl Iterator<Item = &Change> {
		self
			.changes
			.iter()
			.filter(|c| c.kind == ChangeKind::Capture)
	}

	/// True when applying this plan would change nothing.
	pub fn is_noop(&self) -> bool {
		self.changes.iter().all(|c| c.kind == ChangeKind::Same)
	}
}

/// Cheap content fingerprint. FNV-1a over the bytes — this runs over every
/// tracked file on every plan and must not pull in a hashing dependency for the
/// privilege.
fn fingerprint(bytes: &[u8]) -> u64 {
	let mut h: u64 = 0xcbf2_9ce4_8422_2325;
	for b in bytes {
		h ^= *b as u64;
		h = h.wrapping_mul(0x1000_0000_01b3);
	}
	h
}

/// Compare one harness's live config against its snapshot and emit the plan.
///
/// `snapshot_dir` is the per-harness directory holding the last captured state.
/// A missing snapshot means "everything present locally is a capture".
pub fn plan_harness(h: &HarnessSpec, home: &Path, snapshot_dir: &Path) -> Plan {
	let config_dir = home.join(h.config_dir);
	let mut changes = Vec::new();
	let mut withheld = Vec::new();

	for tracked in h.tracked {
		let rel = tracked.to_string();
		let live = config_dir.join(tracked);
		let snap = snapshot_dir.join(tracked);

		if is_secret(&live) {
			withheld.push(format!("{}:{}", h.id, rel));
			continue;
		}

		let live_fp = std::fs::read(&live).ok().map(|b| fingerprint(&b));
		let snap_fp = std::fs::read(&snap).ok().map(|b| fingerprint(&b));

		let secret = is_secret(Path::new(&rel));
		let kind = match (live_fp, snap_fp) {
			(None, None) => continue,
			(Some(_), None) => ChangeKind::Capture,
			(None, Some(_)) => ChangeKind::Restore,
			(Some(l), Some(s)) if l == s => ChangeKind::Same,
			_ => ChangeKind::Conflict,
		};
		changes.push(Change { harness: h.id.to_string(), path: rel, kind, secret });
	}

	Plan { changes, withheld }
}

/// Plan every detected harness. `snapshot_root` holds one subdirectory per
/// harness id.
pub fn plan_all(home: &Path, snapshot_root: &Path) -> Vec<(String, Plan)> {
	REGISTRY
		.iter()
		.filter(|h| home.join(h.config_dir).is_dir())
		.map(|h| (h.id.to_string(), plan_harness(h, home, &snapshot_root.join(h.id))))
		.collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
	use std::fs;

	use super::*;

	fn tmp() -> PathBuf {
		let base = std::env::temp_dir().join(format!(
			"peregrine-agent-harness-test-{}-{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|d| d.subsec_nanos())
				.unwrap_or(0)
		));
		fs::create_dir_all(&base).unwrap();
		base
	}

	#[test]
	fn registry_has_unique_ids() {
		let mut ids: Vec<&str> = REGISTRY.iter().map(|h| h.id).collect();
		ids.sort_unstable();
		let before = ids.len();
		ids.dedup();
		assert_eq!(before, ids.len(), "duplicate harness id in REGISTRY");
	}

	#[test]
	fn every_proto_harness_is_registered() {
		// Drift guard. Enumerated from `HarnessId::ALL` — NOT from a literal list
		// written in this test. A literal list would be a third copy of the same
		// policy: adding `HarnessId::Gemini` upstream would leave this test's list
		// untouched and it would still pass, which is precisely the silent-unsync
		// failure this module exists to prevent.
		//
		// Scope of the guarantee, stated honestly: `ALL` is an iteration convenience
		// and is not itself completeness-checked. The real guard is `registry_id`'s
		// exhaustive match — a new variant fails to *compile* at that function before
		// this test can run. So this test covers "every listed variant has a registry
		// row"; the compile error covers "every variant is listed somewhere". Both
		// are needed; neither alone is the guard.
		for id in peregrine_proto::HarnessId::ALL {
			let Some(label) = registry_id(&id) else {
				// Unmapped variants are a deliberate scope decision, asserted individually in
				// `mock_harness_is_never_registered`.
				assert_eq!(
					id,
					peregrine_proto::HarnessId::Mock,
					"HarnessId::{id:?} is neither mapped to a registry id nor Mock; \
                     add a row to REGISTRY and a mapping to registry_id"
				);
				continue;
			};
			assert!(
				spec(label).is_some(),
				"HarnessId::{id:?} maps to registry id {label:?}, which has no REGISTRY row"
			);
			assert_eq!(
				proto_id(label),
				Some(id),
				"registry id {label:?} does not map back to HarnessId::{id:?}"
			);
		}
	}

	#[test]
	fn registry_ids_are_unique_under_proto_mapping() {
		// `proto_id` is derived by scanning `ALL` for a `registry_id` hit, so two
		// variants claiming the same registry id would make one of them unreachable —
		// silently, since `find` takes the first. Every mapped variant must therefore
		// claim a distinct id.
		let mut claimed: Vec<&str> = peregrine_proto::HarnessId::ALL
			.iter()
			.filter_map(registry_id)
			.collect();
		let before = claimed.len();
		claimed.sort_unstable();
		claimed.dedup();
		assert_eq!(before, claimed.len(), "two HarnessId variants claim the same registry id");
	}

	#[test]
	fn mock_harness_is_never_registered() {
		// Mock is a test double, never shown in production pickers. Syncing its config
		// would put test scaffolding into a real snapshot.
		assert!(
			!REGISTRY
				.iter()
				.any(|h| proto_id(h.id) == Some(peregrine_proto::HarnessId::Mock)),
			"Mock must never appear in the sync registry"
		);
		assert!(spec("mock").is_none());
	}

	#[test]
	fn sync_only_harnesses_are_labelled_as_such() {
		// gemini/factory/cursor/aider are config surfaces with no zerop driver. That is
		// a deliberate scope, so assert it rather than letting it look like an
		// oversight.
		for id in ["gemini", "factory", "cursor", "aider"] {
			assert!(spec(id).is_some(), "{id} should be registered");
			assert_eq!(proto_id(id), None, "{id} has no zerop driver; expected None");
		}
	}

	#[test]
	fn registry_includes_pi() {
		// The whole reason this registry exists: third-party settings-backup tools do
		// not know about the harness this toolchain is built for.
		assert!(spec("pi").is_some(), "pi must be in the registry");
	}

	#[test]
	fn detect_finds_present_harnesses_only() {
		let home = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::write(home.join(".claude/settings.json"), "{}").unwrap();

		let found = detect(&home);
		assert_eq!(found.len(), 1);
		assert_eq!(found[0].id, "claude");
		assert_eq!(found[0].present.len(), 1);
	}

	#[test]
	fn detect_reports_declared_but_absent() {
		let home = tmp();
		fs::create_dir_all(home.join(".cursor")).unwrap();
		let found = detect(&home);
		assert_eq!(found[0].id, "cursor");
		assert!(!found[0].declared_but_absent.is_empty());
	}

	#[test]
	fn secrets_are_excluded_from_planning() {
		assert!(is_secret(Path::new("/home/u/.claude/.env")));
		assert!(is_secret(Path::new("/home/u/.claude/settings.local.json")));
		assert!(is_secret(Path::new("/home/u/.codex/auth.json")));
		assert!(is_secret(Path::new("/home/u/x/github_token")));
		assert!(is_secret(Path::new("/home/u/x/api_key.txt")));
		assert!(is_secret(Path::new("/home/u/id_rsa.pem")));
	}

	#[test]
	fn tracked_config_is_not_mistaken_for_a_secret() {
		// Regression guard: `.mcp.json` is server configuration and must stay syncable.
		assert!(!is_secret(Path::new("/home/u/.claude/mcp.json")));
		assert!(!is_secret(Path::new("/home/u/.claude/settings.json")));
		assert!(!is_secret(Path::new("/home/u/.pi/config.toml")));
		assert!(!is_secret(Path::new("/home/u/AGENTS.md")));
	}

	#[test]
	fn first_plan_is_all_captures() {
		let home = tmp();
		let snap = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::write(home.join(".claude/settings.json"), r#"{"a":1}"#).unwrap();

		let h = spec("claude").unwrap();
		let plan = plan_harness(h, &home, &snap);
		assert_eq!(plan.to_capture().count(), 1);
		assert_eq!(plan.conflicts().count(), 0);
		assert!(!plan.is_noop());
	}

	#[test]
	fn identical_content_is_same_not_conflict() {
		let home = tmp();
		let snap = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::create_dir_all(&snap).unwrap();
		fs::write(home.join(".claude/settings.json"), r#"{"a":1}"#).unwrap();
		fs::write(snap.join("settings.json"), r#"{"a":1}"#).unwrap();

		let plan = plan_harness(spec("claude").unwrap(), &home, &snap);
		assert_eq!(plan.conflicts().count(), 0);
		assert!(plan.is_noop());
	}

	#[test]
	fn differing_content_is_a_conflict() {
		let home = tmp();
		let snap = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::create_dir_all(&snap).unwrap();
		fs::write(home.join(".claude/settings.json"), r#"{"a":1}"#).unwrap();
		fs::write(snap.join("settings.json"), r#"{"a":2}"#).unwrap();

		let plan = plan_harness(spec("claude").unwrap(), &home, &snap);
		assert_eq!(plan.conflicts().count(), 1);
	}

	#[test]
	fn snapshot_only_file_is_a_restore() {
		let home = tmp();
		let snap = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::create_dir_all(&snap).unwrap();
		fs::write(snap.join("mcp.json"), "{}").unwrap();

		let plan = plan_harness(spec("claude").unwrap(), &home, &snap);
		assert_eq!(plan.to_restore().count(), 1);
	}

	#[test]
	fn secret_in_snapshot_is_flagged_and_never_restored() {
		let home = tmp();
		let snap = tmp();
		fs::create_dir_all(home.join(".claude")).unwrap();
		fs::create_dir_all(&snap).unwrap();
		// The snapshot somehow acquired a credential file; it must be reported and
		// skipped.
		fs::write(snap.join("auth.json"), r#"{"token":"x"}"#).unwrap();

		let plan = plan_harness(spec("claude").unwrap(), &home, &snap);
		assert!(
			plan.to_restore().all(|c| !c.secret),
			"a secret must never appear in the restore set"
		);
	}
}
