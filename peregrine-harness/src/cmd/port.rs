//! `peregrine port` — SEM-0001 semantic-porting execution.
//!
//! `peregrine port intake` implements SEM-0001 §5.1 (Intake): scaffold a Port
//! Manifest matching
//! `sanguinehost/semport/schemas/semport-manifest.schema.json` before any
//! meaningful implementation starts. Later phases (inventory, map, verify) are
//! separate subcommands that read and update the same manifest —
//! not implemented here yet.
//!
//! See `sanguinehost/semport/EXECUTION-VIA-PEREGRINE-CARETAKER-2026-09-27.md`
//! for the full phase-to-owner mapping this subcommand is phase 1 of.

use std::{
	fs,
	path::{Path, PathBuf},
};

use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, parse_surface, render_surface},
};

const PORT_CLASSES: &[&str] = &[
	"research",
	"spec",
	"backend",
	"frontend",
	"connector",
	"workflow",
	"data_model",
	"migration",
	"full_slice",
];
const LICENSE_CLASSES: &[&str] = &["permissive", "copyleft", "proprietary", "unclear", "internal"];

pub fn run(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("intake") => intake(&args[1..]),
		Some("find-by-source") => find_by_source(&args[1..]),
		Some(other) => Err(Error::new(PortUsage(format!("unknown port subcommand: {other}")))),
		None => Err(Error::new(PortUsage(
			"usage: peregrine port intake [options] | peregrine port find-by-source [options]".into(),
		))),
	}
}

/// SEM-0001 upstream-monitoring support: which manifests reference a given
/// source URL. Used to correlate a webfold-detected upstream change (see
/// sanguinehost/semport/UPSTREAM-MONITORING-VIA-WEBHOOKS-2026-09-27.md) back
/// to every Port Manifest it affects, before emitting an upstream.* event.
fn find_by_source(args: &[String]) -> Result<(), Error> {
	let source_url = req(args, "--source-url")?;
	let search_root = opt(args, "--search-root")
		.map(PathBuf::from)
		.unwrap_or_else(|| PathBuf::from("."));

	let mut manifest_paths = Vec::new();
	collect_manifests(&search_root, &mut manifest_paths)
		.map_err(|e| crate::error::wrap(e.to_string()))?;

	let mut matches = Vec::new();
	for path in manifest_paths {
		let text = match fs::read_to_string(&path) {
			Ok(t) => t,
			Err(_) => continue, // unreadable file — skip, don't fail the whole scan
		};
		let Ok(term) = parse_surface(Surface::Json, &text) else {
			continue; // not valid JSON — skip, don't fail the whole scan
		};
		let Some(id) = get_str(&term, "id") else {
			continue;
		};
		let Some(status) = get_str(&term, "status") else {
			continue;
		};
		let source_systems = get_array(&term, "source_systems");
		let references_source = source_systems
			.iter()
			.any(|s| get_str(s, "url").as_deref() == Some(source_url.as_str()));
		if references_source {
			matches.push(SyntaxTerm::Bu(vec![
				("id".into(), SyntaxTerm::B(Atom::Str(id))),
				("status".into(), SyntaxTerm::B(Atom::Str(status))),
				("manifest_path".into(), SyntaxTerm::B(Atom::Str(path.display().to_string()))),
			]));
		}
	}

	println!(
		"{}",
		render_surface(
			&SyntaxTerm::Bu(vec![
				("source_url".into(), SyntaxTerm::B(Atom::Str(source_url))),
				("affected_manifest_count".into(), SyntaxTerm::B(Atom::Num(matches.len().to_string()))),
				("affected_manifests".into(), SyntaxTerm::Fourth(matches)),
			]),
			Surface::Json,
		)
	);
	Ok(())
}

/// Recursively find `.semport/manifests/*.json` files under `root`, skipping
/// directories that are never worth descending into (VCS internals, build
/// output, dependency trees) so this stays fast on a real workspace.
fn collect_manifests(root: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
	const SKIP_DIRS: &[&str] = &["target", "node_modules", ".git", ".cache", "dist", "build"];
	if !root.is_dir() {
		return Ok(());
	}
	for entry in fs::read_dir(root)? {
		let entry = entry?;
		let path = entry.path();
		let file_type = entry.file_type()?;
		if file_type.is_dir() {
			let name = entry.file_name();
			let name = name.to_string_lossy();
			if SKIP_DIRS.contains(&name.as_ref()) {
				continue;
			}
			if path.ends_with(".semport/manifests") {
				for f in fs::read_dir(&path)? {
					let f = f?;
					if f.path().extension().and_then(|e| e.to_str()) == Some("json") {
						out.push(f.path());
					}
				}
				continue;
			}
			collect_manifests(&path, out)?;
		}
	}
	Ok(())
}

/// Read a string field out of a `SyntaxTerm::Bu` object. `None` if the term
/// isn't an object or the key is absent/non-string.
fn get_str(term: &SyntaxTerm, key: &str) -> Option<String> {
	let SyntaxTerm::Bu(fields) = term else {
		return None;
	};
	fields
		.iter()
		.find(|(k, _)| k == key)
		.and_then(|(_, v)| match v {
			SyntaxTerm::B(Atom::Str(s)) => Some(s.clone()),
			_ => None,
		})
}

/// Read an array field out of a `SyntaxTerm::Bu` object as its element list.
/// Empty if the term isn't an object, the key is absent, or it's not an array.
fn get_array(term: &SyntaxTerm, key: &str) -> Vec<SyntaxTerm> {
	let SyntaxTerm::Bu(fields) = term else {
		return Vec::new();
	};
	fields
		.iter()
		.find(|(k, _)| k == key)
		.and_then(|(_, v)| match v {
			SyntaxTerm::Fourth(items) => Some(items.clone()),
			_ => None,
		})
		.unwrap_or_default()
}

fn intake(args: &[String]) -> Result<(), Error> {
	let source_name = req(args, "--source-name")?;
	let source_url = req(args, "--source-url")?;
	let retrieved_at = req(args, "--retrieved-at")?;
	validate_date(&retrieved_at)?;

	let target_name = req(args, "--target-name")?;
	let target_repo = req(args, "--target-repo")?;

	let source_commit = opt(args, "--source-commit");
	let source_tag = opt(args, "--source-tag");
	let source_license = opt(args, "--source-license");
	let source_notes = opt(args, "--source-notes");

	let target_branch = opt(args, "--target-branch");
	let target_notes = opt(args, "--target-notes");

	let port_classes = opt_multi(args, "--port-class");
	for class in &port_classes {
		if !PORT_CLASSES.contains(&class.as_str()) {
			return Err(Error::new(PortUsage(format!(
				"invalid --port-class {class}; must be one of {}",
				PORT_CLASSES.join(", ")
			))));
		}
	}

	let license_classification_given = opt(args, "--license-classification");
	let license_classification = license_classification_given
		.clone()
		.unwrap_or_else(|| "unclear".into());
	if !LICENSE_CLASSES.contains(&license_classification.as_str()) {
		return Err(Error::new(PortUsage(format!(
			"invalid --license-classification {license_classification}; must be one of {}",
			LICENSE_CLASSES.join(", ")
		))));
	}
	let license_copying_allowed = has_flag(args, "--license-copying-allowed");
	let license_notes = opt(args, "--license-notes").unwrap_or_else(|| {
		if license_classification_given.is_some() {
			"Classification provided at intake; still verify against SEM-0001 §5.2's \
             permitted-actions table before implementation begins."
				.into()
		} else {
			"Not yet reviewed — SEM-0001 5.2 (License and Supply-Chain Review) must classify \
             this before implementation begins."
				.into()
		}
	});
	if license_classification == "unclear" && license_copying_allowed {
		return Err(Error::new(PortUsage(
            "--license-copying-allowed cannot be set while --license-classification is unclear (SEM-MUST-4.4)".into(),
        )));
	}

	let year = &retrieved_at[0..4];
	let id = opt(args, "--id")
		.unwrap_or_else(|| format!("semport-{year}-{}-{}", slug(&source_name), slug(&target_name)));
	if !id.starts_with("semport-") || id.len() < "semport-YYYY-x".len() {
		return Err(Error::new(PortUsage(format!(
			"--id {id} does not match ^semport-[0-9]{{4}}-[a-z0-9-]+$"
		))));
	}

	let supersedes = opt(args, "--supersedes");
	if let Some(prior) = &supersedes {
		if !prior.starts_with("semport-") || prior.len() < "semport-YYYY-x".len() {
			return Err(Error::new(PortUsage(format!(
				"--supersedes {prior} does not match ^semport-[0-9]{{4}}-[a-z0-9-]+$"
			))));
		}
		if prior == &id {
			return Err(Error::new(PortUsage("--supersedes cannot reference this same --id".into())));
		}
	}

	let title = opt(args, "--title")
		.unwrap_or_else(|| format!("Semantic port: {source_name} -> {target_name}"));

	let out_path = opt(args, "--out").map(PathBuf::from).unwrap_or_else(|| {
		Path::new(&target_repo)
			.join(".semport")
			.join("manifests")
			.join(format!("{id}.json"))
	});
	let force = has_flag(args, "--force");
	if out_path.exists() && !force {
		return Err(Error::new(PortUsage(format!(
			"{} already exists; pass --force to overwrite an existing manifest",
			out_path.display()
		))));
	}

	let mut source_system = vec![
		("name".into(), SyntaxTerm::B(Atom::Str(source_name))),
		("url".into(), SyntaxTerm::B(Atom::Str(source_url))),
		("retrieved_at".into(), SyntaxTerm::B(Atom::Str(retrieved_at))),
	];
	if let Some(v) = source_commit {
		source_system.push(("commit".into(), SyntaxTerm::B(Atom::Str(v))));
	}
	if let Some(v) = source_tag {
		source_system.push(("tag".into(), SyntaxTerm::B(Atom::Str(v))));
	}
	if let Some(v) = source_license {
		source_system.push(("license".into(), SyntaxTerm::B(Atom::Str(v))));
	}
	if let Some(v) = source_notes {
		source_system.push(("notes".into(), SyntaxTerm::B(Atom::Str(v))));
	}

	let mut target_system = vec![
		("name".into(), SyntaxTerm::B(Atom::Str(target_name))),
		("repo_path".into(), SyntaxTerm::B(Atom::Str(target_repo))),
	];
	if let Some(v) = target_branch {
		target_system.push(("branch".into(), SyntaxTerm::B(Atom::Str(v))));
	}
	if let Some(v) = target_notes {
		target_system.push(("notes".into(), SyntaxTerm::B(Atom::Str(v))));
	}

	let mut manifest_fields = vec![
		("id".into(), SyntaxTerm::B(Atom::Str(id.clone()))),
		("title".into(), SyntaxTerm::B(Atom::Str(title))),
		("status".into(), SyntaxTerm::B(Atom::Str("draft".into()))),
	];
	if let Some(prior) = &supersedes {
		manifest_fields.push(("supersedes".into(), SyntaxTerm::B(Atom::Str(prior.clone()))));
	}
	manifest_fields.extend(vec![
		("source_systems".into(), SyntaxTerm::Fourth(vec![SyntaxTerm::Bu(source_system)])),
		("target_systems".into(), SyntaxTerm::Fourth(vec![SyntaxTerm::Bu(target_system)])),
		(
			"port_class".into(),
			SyntaxTerm::Fourth(
				port_classes
					.into_iter()
					.map(|c| SyntaxTerm::B(Atom::Str(c)))
					.collect(),
			),
		),
		(
			"license_posture".into(),
			SyntaxTerm::Bu(vec![
				("classification".into(), SyntaxTerm::B(Atom::Str(license_classification))),
				("copying_allowed".into(), SyntaxTerm::B(Atom::Bool(license_copying_allowed))),
				("notes".into(), SyntaxTerm::B(Atom::Str(license_notes))),
			]),
		),
		("selected_semantics".into(), SyntaxTerm::Fourth(vec![])),
		("rejected_semantics".into(), SyntaxTerm::Fourth(vec![])),
		("deferred_semantics".into(), SyntaxTerm::Fourth(vec![])),
		("target_mappings".into(), SyntaxTerm::Fourth(vec![])),
		("verification".into(), SyntaxTerm::Fourth(vec![])),
		("residual_risks".into(), SyntaxTerm::Fourth(vec![])),
	]);
	let manifest = SyntaxTerm::Bu(manifest_fields);

	if let Some(parent) = out_path.parent() {
		fs::create_dir_all(parent).map_err(|e| crate::error::wrap(e.to_string()))?;
	}
	let rendered = render_surface(&manifest, Surface::Json);
	fs::write(&out_path, &rendered).map_err(|e| crate::error::wrap(e.to_string()))?;

	let mut summary_fields = vec![
		("id".into(), SyntaxTerm::B(Atom::Str(id))),
		("status".into(), SyntaxTerm::B(Atom::Str("draft".into()))),
		("manifest_path".into(), SyntaxTerm::B(Atom::Str(out_path.display().to_string()))),
	];
	if let Some(prior) = supersedes {
		summary_fields.push(("supersedes".into(), SyntaxTerm::B(Atom::Str(prior))));
	}
	summary_fields.push((
		"next".into(),
		SyntaxTerm::B(Atom::Str(
			"SEM-0001 5.2: confirm license_posture, then 5.3 semantic inventory".into(),
		)),
	));
	println!("{}", render_surface(&SyntaxTerm::Bu(summary_fields), Surface::Json,));
	Ok(())
}

fn req(args: &[String], flag: &str) -> Result<String, Error> {
	opt(args, flag).ok_or_else(|| Error::new(PortUsage(format!("missing required {flag}"))))
}

fn opt(args: &[String], flag: &str) -> Option<String> {
	args
		.iter()
		.position(|a| a == flag)
		.and_then(|i| args.get(i + 1).cloned())
}

fn opt_multi(args: &[String], flag: &str) -> Vec<String> {
	args
		.iter()
		.zip(args.iter().skip(1))
		.filter(|(a, _)| a.as_str() == flag)
		.map(|(_, v)| v.clone())
		.collect()
}

fn has_flag(args: &[String], flag: &str) -> bool {
	args.iter().any(|a| a == flag)
}

fn validate_date(s: &str) -> Result<(), Error> {
	let ok = s.len() == 10
		&& s.as_bytes()[4] == b'-'
		&& s.as_bytes()[7] == b'-'
		&& s.chars().enumerate().all(|(i, c)| match i {
			4 | 7 => c == '-',
			_ => c.is_ascii_digit(),
		});
	if ok {
		Ok(())
	} else {
		Err(Error::new(PortUsage(format!("--retrieved-at {s} must be YYYY-MM-DD"))))
	}
}

fn slug(s: &str) -> String {
	let mut out = String::with_capacity(s.len());
	let mut last_dash = false;
	for c in s.to_ascii_lowercase().chars() {
		if c.is_ascii_alphanumeric() {
			out.push(c);
			last_dash = false;
		} else if !last_dash {
			out.push('-');
			last_dash = true;
		}
	}
	out.trim_matches('-').to_string()
}

#[derive(Debug)]
struct PortUsage(String);
impl std::fmt::Display for PortUsage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for PortUsage {}
