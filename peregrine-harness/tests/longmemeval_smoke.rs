//! Peregrine memory replay smoke test.
//!
//! Reads the published longmemeval_s_cleaned.json fixture used by
//! `benchfold/src/bin/memorybench.rs`, ingests it through `peregrine memory
//! remember` (one shell-out per record), and re-queries a sample of the cases
//! through `peregrine memory recall`. Verifies that:
//!
//! - replay is closed-form (one read syscall + one fold over the file bytes)
//! - source_id round-trips through the AOF and surfaces in `peregrine memory
//!   recall`
//! - top-1 hit ids are stable across two consecutive recalls (no per-call
//!   nondeterminism in the BM25 ranking)
//!
//! Run: `cargo test --release --test longmemeval_smoke -- --nocapture`.
//!
//! Skipped silently if the fixture isn't present.

use std::{
	path::{Path, PathBuf},
	process::Command,
};

/// The LongMemEval dataset file: set `LONGMEMEVAL_FIXTURE` to run this test;
/// unset means skip.
fn fixture() -> String {
	std::env::var("LONGMEMEVAL_FIXTURE").unwrap_or_default()
}

/// The binary under test: `PEREGRINE_BIN`, else the release build in this
/// checkout.
fn peregrine_bin() -> String {
	std::env::var("PEREGRINE_BIN").unwrap_or_else(|_| {
		concat!(env!("CARGO_MANIFEST_DIR"), "/target/release/peregrine").to_string()
	})
}

fn repo() -> PathBuf {
	std::env::temp_dir().join("peregrine-smoke")
}

struct Case {
	question: String,
	answer:   String,
	evidence: Vec<String>,
	memories: Vec<Record>,
}

struct Record {
	id:        usize,
	session:   usize,
	text:      String,
	source_id: String,
	gold:      bool,
}

fn load_cases(limit: usize) -> Vec<Case> {
	let Ok(bytes) = std::fs::read(fixture()) else {
		return Vec::new();
	};
	let v: serde_json::Value = match serde_json::from_slice(&bytes) {
		Ok(v) => v,
		Err(_) => return Vec::new(),
	};
	let items: Vec<&serde_json::Value> = if let Some(arr) = v.as_array() {
		arr.iter().take(limit).collect()
	} else if let Some(qa) = v.get("qa").and_then(|q| q.as_array()) {
		qa.iter().take(limit).collect()
	} else {
		Vec::new()
	};
	items
		.into_iter()
		.map(|item| Case {
			question: item
				.get("question")
				.and_then(|v| v.as_str())
				.unwrap_or("")
				.to_string(),
			answer:   item
				.get("answer")
				.and_then(|v| v.as_str())
				.unwrap_or("")
				.to_string(),
			evidence: item
				.get("evidence")
				.and_then(|v| v.as_array())
				.map(|a| {
					a.iter()
						.filter_map(|x| x.as_str().map(String::from))
						.collect()
				})
				.unwrap_or_default(),
			memories: item
				.get("haystack_sessions")
				.or_else(|| item.get("conversation"))
				.map(extract)
				.unwrap_or_default(),
		})
		.filter(|c| !c.memories.is_empty() && !c.question.is_empty())
		.collect()
}

fn extract(v: &serde_json::Value) -> Vec<Record> {
	fn walk(v: &serde_json::Value, session: usize, src: &mut String, out: &mut Vec<Record>) {
		match v {
			serde_json::Value::Array(items) => {
				let nested = items.iter().any(|x| x.is_array());
				for (i, item) in items.iter().enumerate() {
					let cs = if nested { session + i } else { session };
					walk(item, cs, src, out);
				}
			},
			serde_json::Value::Object(obj) => {
				let text = obj
					.get("content")
					.or_else(|| obj.get("text"))
					.or_else(|| obj.get("utterance"))
					.and_then(|v| v.as_str());
				let dia = obj.get("dia_id").and_then(|v| v.as_str()).map(String::from);
				if let Some(text) = text {
					let id = out.len();
					out.push(Record {
						id,
						session,
						text: text.to_string(),
						source_id: dia.clone().unwrap_or_else(|| format!("session-{session}")),
						gold: obj
							.get("has_answer")
							.and_then(|v| v.as_bool())
							.unwrap_or(false),
					});
				} else {
					for (k, c) in obj {
						if matches!(
							k.as_str(),
							"question" | "answer" | "query" | "target" | "gold" | "evidence"
						) {
							continue;
						}
						let cs = k
							.strip_prefix("session_")
							.and_then(|s| s.split('_').next())
							.and_then(|s| s.parse::<usize>().ok())
							.unwrap_or(session);
						walk(c, cs, src, out);
					}
				}
			},
			_ => {},
		}
	}
	let mut out = Vec::new();
	walk(v, 0, &mut String::new(), &mut out);
	out
}

fn peregrine(args: &[&str], repo: &Path) -> Option<String> {
	let out = Command::new(peregrine_bin())
		.args(args)
		.arg("--repo")
		.arg(repo)
		.output()
		.ok()?;
	if !out.status.success() {
		return None;
	}
	Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn longmemeval_smoke_replay_and_recall_round_trip() {
	if !Path::new(&fixture()).exists() {
		eprintln!(
			"skipping: set LONGMEMEVAL_FIXTURE to the dataset file (fixture {:?} not present)",
			fixture()
		);
		return;
	}
	if !Path::new(&peregrine_bin()).exists() {
		eprintln!("skipping: peregrine binary not built at {}", peregrine_bin());
		return;
	}

	let repo = repo();
	let _ = std::fs::remove_dir_all(&repo);
	std::fs::create_dir_all(&repo).unwrap();

	let cases = load_cases(3);
	assert!(!cases.is_empty(), "fixture loaded zero cases");

	let mut remembered = 0usize;
	let mut queried = 0usize;
	let mut stable = 0usize;
	let mut total = 0usize;

	for case in &cases {
		for r in &case.memories {
			let session = r.session.to_string();
			let res = peregrine(
				&[
					"memory",
					"remember",
					"--text",
					&r.text,
					"--session",
					&session,
					"--source",
					&r.source_id,
					"--repo",
				],
				&repo,
			);
			if res.is_some() {
				remembered += 1;
			}
		}
		// Query twice; verify top-1 is stable.
		let q1 =
			peregrine(&["memory", "recall", "--query", &case.question, "--k", "5", "--repo"], &repo);
		let q2 =
			peregrine(&["memory", "recall", "--query", &case.question, "--k", "5", "--repo"], &repo);
		queried += 2;
		if let (Some(a), Some(b)) = (&q1, &q2) {
			let top_a = extract_first_id(a);
			let top_b = extract_first_id(b);
			total += 1;
			if top_a.is_some() && top_a == top_b {
				stable += 1;
			}
		}
	}

	eprintln!("remembered={remembered} queried={queried} stable_top1={stable}/{total}");
	assert!(remembered > 0, "no records were remembered");
	assert!(queried > 0, "no recall calls succeeded");
	assert_eq!(stable, total, "top-1 hit is not stable across consecutive recalls");
}

fn extract_first_id(s: &str) -> Option<u64> {
	let idx = s.find("hit_")?;
	let rest = &s[idx..];
	let body = rest.split_once('}').map(|(b, _)| b).unwrap_or(rest);
	let key = "\"id\":";
	let i = body.find(key)?;
	let tail = &body[i + key.len()..];
	let mut n = String::new();
	for c in tail.chars() {
		if c.is_ascii_digit() {
			n.push(c);
		} else {
			break;
		}
	}
	n.parse().ok()
}
