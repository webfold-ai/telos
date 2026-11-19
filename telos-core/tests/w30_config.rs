//! W30 acceptance tests for the config core (T1–T4).
//!
//! Each named control in `docs/waves/w30-config-and-overlays.md` §3 has a test
//! here except the TUI/CLI byte round-trip, which is deferred with the overlay
//! (the CLI half is proven in `w30_cli.rs`).

use std::path::{Path, PathBuf};

use telos_core::settings::edit::{apply_edit, apply_unset, parse_set_arg};
use telos_core::settings::events::{config_change, is_boundary, Actor};
use telos_core::settings::import::{import, strip_jsonc, ImportTool, Verdict};
use telos_core::settings::merge::{LeafVal, Patch};
use telos_core::settings::{
    defaults_layer, flatten_document, load_layers, parse_layer, schema_json, Layer, LayerEntry,
    LayerId, LoadOptions, Settings,
};

// ---------------------------------------------------------------- temp dirs

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("intent-w30-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn layer(id: LayerId, entries: &[(&str, Patch)]) -> Layer {
    Layer {
        id,
        file: None,
        entries: entries
            .iter()
            .map(|(path, patch)| LayerEntry {
                path: (*path).to_string(),
                patch: patch.clone(),
                line: None,
            })
            .collect(),
    }
}

fn s(value: &str) -> LeafVal {
    LeafVal::Str(value.to_string())
}

fn list(items: &[&str]) -> LeafVal {
    LeafVal::List(items.iter().map(|v| s(v)).collect())
}

// ------------------------------------------------------- C1: unknown key

#[test]
fn unknown_key_is_a_hard_error_with_a_suggestion() {
    let dir = TempDir::new("unknown");
    std::fs::create_dir_all(dir.path().join(".intent")).unwrap();
    std::fs::write(
        dir.path().join(".intent/config.toml"),
        "schema_version = 1\nmodle = \"x\"\n",
    )
    .unwrap();
    let err = load_layers(&LoadOptions {
        workdir: dir.path().to_path_buf(),
        home: dir.path().to_path_buf(),
        sets: vec![],
    })
    .expect_err("a typo MUST fail startup, not fall back to a default");
    assert!(err.message.contains("unknown key `modle`"), "{err}");
    assert_eq!(err.suggestion.as_deref(), Some("model"), "{err}");
    assert!(err.to_string().contains("did you mean `model`?"), "{err}");
}

#[test]
fn unknown_nested_key_is_a_hard_error() {
    let dir = TempDir::new("unknown-nested");
    let text = "schema_version = 1\n[model.roles]\ncritiic = \"x\"\n";
    std::fs::create_dir_all(dir.path().join(".intent")).unwrap();
    std::fs::write(dir.path().join(".intent/config.toml"), text).unwrap();
    let err = load_layers(&LoadOptions {
        workdir: dir.path().to_path_buf(),
        home: dir.path().to_path_buf(),
        sets: vec![],
    })
    .expect_err("nested typo MUST fail");
    assert!(err.message.contains("unknown key `critiic`"), "{err}");
    assert_eq!(err.suggestion.as_deref(), Some("critic"), "{err}");
}

#[test]
fn future_schema_version_is_refused() {
    let text = "schema_version = 99\n";
    let err = parse_layer(LayerId::User, None, text).expect_err("future version MUST refuse");
    assert!(
        err.message.contains("unsupported schema_version 99"),
        "{err}"
    );
}

// ------------------------------------------------- C2: provenance + determinism

#[test]
fn provenance_is_deterministic_and_shows_shadowed_values() {
    let dir = TempDir::new("prov");
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    std::fs::create_dir_all(home.join(".intent")).unwrap();
    std::fs::create_dir_all(work.join(".intent")).unwrap();
    std::fs::write(
        home.join(".intent/config.toml"),
        "[model.roles]\ncritic = \"deepseek/deepseek-pro\"\n",
    )
    .unwrap();
    std::fs::write(
        work.join(".intent/config.toml"),
        "[model.roles]\ncritic = \"local/overridden\"\n",
    )
    .unwrap();

    let options = LoadOptions {
        workdir: work,
        home,
        sets: vec![],
    };
    let a = load_layers(&options).unwrap();
    let b = load_layers(&options).unwrap();
    assert_eq!(a, b, "two loads differ");
    assert_eq!(a.render_provenance(), b.render_provenance());
    assert_eq!(a.render_plain(), b.render_plain());

    // The user value shadows the default; the project value shadows the user.
    assert_eq!(a.get("model.roles.critic"), Some(&s("local/overridden")));
    let shadows = &a.shadowed["model.roles.critic"];
    assert_eq!(shadows.len(), 2, "default and user must both be shadowed");
    assert_eq!(shadows[0].value, s("deepseek/deepseek-chat"));
    assert_eq!(shadows[1].value, s("deepseek/deepseek-pro"));
    let rendered = a.render_provenance();
    assert!(
        rendered.contains("model.roles.critic (shadowed)"),
        "{rendered}"
    );
    assert!(rendered.contains("project"), "{rendered}");
    assert!(
        rendered.contains("default (defaults_version 1)"),
        "{rendered}"
    );
}

#[test]
fn key_order_in_a_file_does_not_change_effective_values() {
    let text_a = "schema_version = 1\n[log]\nlevel = \"debug\"\nverbosity = \"verbose\"\n";
    let text_b = "schema_version = 1\n[log]\nverbosity = \"verbose\"\nlevel = \"debug\"\n";
    let a = parse_layer(LayerId::Project, None, text_a).unwrap();
    let b = parse_layer(LayerId::Project, None, text_b).unwrap();
    let merged_a = telos_core::settings::merge_effective(&[defaults_layer().unwrap(), a]).unwrap();
    let merged_b = telos_core::settings::merge_effective(&[defaults_layer().unwrap(), b]).unwrap();
    assert_eq!(merged_a.values, merged_b.values);
    assert_eq!(merged_a.render_plain(), merged_b.render_plain());
}

// ----------------------------------------------------- C10: merge rules

#[test]
fn merge_rules_scalars_maps_lists_null() {
    let defaults = layer(
        LayerId::Defaults,
        &[
            ("theme", Patch::Set(s("calm"))),
            ("permissions.allow", Patch::Set(list(&["default-rule"]))),
            ("model.roles.critic", Patch::Set(s("default/critic"))),
        ],
    );
    let user = layer(
        LayerId::User,
        &[
            ("theme", Patch::Set(s("dark"))),
            ("permissions.allow", Patch::Set(list(&["user-rule"]))),
            ("model.roles.critic", Patch::Set(s("user/critic"))),
        ],
    );
    // project replaces the list, appends one more rule, and only touches a sibling role.
    let project = layer(
        LayerId::Project,
        &[
            ("permissions.allow", Patch::Set(list(&["project-rule"]))),
            ("permissions.allow", Patch::Append(vec![s("appended")])),
            ("model.roles.policy", Patch::Set(s("project/policy"))),
        ],
    );
    // local resets the theme to the lower layer.
    let local = layer(LayerId::Local, &[("theme", Patch::Null)]);

    let effective =
        telos_core::settings::merge_effective(&[defaults, user, project, local]).unwrap();
    assert_eq!(
        effective.get("theme"),
        Some(&s("dark")),
        "null resets to lower"
    );
    assert_eq!(
        effective.get("permissions.allow"),
        Some(&list(&["project-rule", "appended"]))
    );
    assert_eq!(effective.get("model.roles.critic"), Some(&s("user/critic")));
    assert_eq!(
        effective.get("model.roles.policy"),
        Some(&s("project/policy"))
    );
}

#[test]
fn append_requires_a_list() {
    let base = layer(LayerId::Defaults, &[("theme", Patch::Set(s("calm")))]);
    let user = layer(LayerId::User, &[("theme", Patch::Append(vec![s("x")]))]);
    let err = telos_core::settings::merge_effective(&[base, user]).unwrap_err();
    assert!(err.message.contains("`+=` requires a list"), "{err}");
}

#[test]
fn set_arg_parses_append_and_null() {
    let append = parse_set_arg("permissions.allow+=[\"a\"]", LayerId::Session, Actor::Cli).unwrap();
    assert_eq!(append.patch, Patch::Append(vec![s("a")]));
    let reset = parse_set_arg("theme=null", LayerId::Session, Actor::Cli).unwrap();
    assert_eq!(reset.patch, Patch::Null);
    let set = parse_set_arg("theme=\"dark\"", LayerId::Session, Actor::Cli).unwrap();
    assert_eq!(set.patch, Patch::Set(s("dark")));
    let bad = parse_set_arg("theme+=3", LayerId::Session, Actor::Cli).unwrap_err();
    assert!(bad.message.contains("requires a list"), "{bad}");
}

// ------------------------------------------------------- C6: secrets

#[test]
fn literal_secret_is_a_hard_error() {
    for text in [
        "[providers.deepseek]\napi_key = \"sk-abcdefghijkl\"\n",
        "credentials.deepseek = \"sk-abcdefghijkl\"\n",
        "[credentials.openai]\nsource = \"env\"\nsecret = \"hunter2hunter2\"\n",
    ] {
        let err = parse_layer(LayerId::User, None, text).unwrap_err();
        assert!(
            err.message.contains("literal secret"),
            "text {text:?} gave {err}"
        );
    }
}

#[test]
fn secret_reference_is_accepted_and_the_value_is_never_echoed() {
    let text = "[credentials.deepseek]\nsource = \"opencode-auth\"\nopt_in = true\nprovider = \"deepseek\"\n";
    let settings: Settings = telos_core::settings::parse_strict(text, Path::new("t")).unwrap();
    let reference = &settings.credentials["deepseek"];
    assert!(reference.opt_in);
    assert_eq!(
        reference.source,
        telos_core::settings::model::SecretSource::OpencodeAuth
    );

    // A change event for a secret path is redacted on every surface.
    let change = config_change(
        "credentials.deepseek",
        None,
        Some(&s("sk-live-secret-value")),
        LayerId::User,
        Some(Path::new("~/.intent/config.toml")),
        Actor::Cli,
    );
    assert_eq!(change.new.as_deref(), Some(telos_core::settings::REDACTED));
    assert!(
        !change.to_jsonl().contains("sk-live"),
        "{}",
        change.to_jsonl()
    );
}

#[test]
fn session_set_entries_are_validated_like_file_layers() {
    let dir = TempDir::new("set-validate");
    let opts = |sets: Vec<String>| LoadOptions {
        workdir: dir.path().to_path_buf(),
        home: dir.path().to_path_buf(),
        sets,
    };

    let err = load_layers(&opts(vec!["modle=\"x\"".into()])).unwrap_err();
    assert!(err.message.contains("unknown key `modle`"), "{err}");
    assert_eq!(err.suggestion.as_deref(), Some("model"), "{err}");

    let err = load_layers(&opts(vec!["theme=3".into()])).unwrap_err();
    assert!(err.message.contains("expected a string"), "{err}");

    let err = load_layers(&opts(vec![
        "credentials.deepseek=\"sk-abcdefghijkl\"".into()
    ]))
    .unwrap_err();
    assert!(err.message.contains("literal secret"), "{err}");

    // A valid session override still loads and wins.
    let effective = load_layers(&opts(vec!["theme=\"dark\"".into()])).unwrap();
    assert_eq!(effective.get("theme"), Some(&s("dark")));
}

#[test]
fn text_renderers_redact_secret_values() {
    // A secret-named value at `providers.<name>.api_key` (no secret-looking
    // prefix) and a secret-looking value at a non-secret path.
    let layers = [
        layer(LayerId::Defaults, &[("theme", Patch::Set(s("calm")))]),
        layer(
            LayerId::User,
            &[
                (
                    "providers.deepseek.api_key",
                    Patch::Set(s("plainvalue-not-prefixed")),
                ),
                ("log.level", Patch::Set(s("sk-abcdefghijkl"))),
            ],
        ),
    ];
    let effective = telos_core::settings::merge_effective(&layers).unwrap();
    let plain = effective.render_plain();
    let provenance = effective.render_provenance();
    assert!(!plain.contains("plainvalue"), "{plain}");
    assert!(!plain.contains("sk-abcdefghijkl"), "{plain}");
    assert!(!provenance.contains("sk-abcdefghijkl"), "{provenance}");
    assert!(plain.contains(telos_core::settings::REDACTED), "{plain}");
    assert!(
        provenance.contains(telos_core::settings::REDACTED),
        "{provenance}"
    );
}

#[test]
fn event_redacts_a_secret_looking_value_at_a_non_secret_path() {
    let change = config_change(
        "theme",
        Some(&s("sk-abcdefghijkl")),
        Some(&s("sk-abcdefghijkl")),
        LayerId::User,
        None,
        Actor::Cli,
    );
    assert_eq!(change.old.as_deref(), Some(telos_core::settings::REDACTED));
    assert_eq!(change.new.as_deref(), Some(telos_core::settings::REDACTED));
    assert!(!change.to_jsonl().contains("sk-"), "{}", change.to_jsonl());

    // The unredacted value is still the TOML-shaped string for a plain value.
    let plain = config_change(
        "theme",
        Some(&s("calm")),
        Some(&s("dark")),
        LayerId::User,
        None,
        Actor::Cli,
    );
    assert_eq!(plain.new.as_deref(), Some("\"dark\""));
}

#[test]
fn redaction_hides_live_looking_values_anywhere() {
    assert_eq!(
        telos_core::settings::secret::redact("theme", "sk-abcdefghijkl"),
        telos_core::settings::REDACTED
    );
    assert_eq!(
        telos_core::settings::secret::redact("credentials.deepseek", "whatever"),
        telos_core::settings::REDACTED
    );
    assert_eq!(
        telos_core::settings::secret::redact("theme", "dark"),
        "dark"
    );
}

// ------------------------------------------------------- C3: edit preserves comments

#[test]
fn edit_preserves_comments_and_only_touches_the_key() {
    let text = "\
# top comment
schema_version = 1
theme = \"calm\" # keep me

[model.roles]
# role comment
critic = \"deepseek/deepseek-chat\"
";
    let edit = parse_set_arg(
        "model.roles.critic=\"deepseek/deepseek-pro\"",
        LayerId::User,
        Actor::Cli,
    )
    .unwrap();
    let edited = apply_edit(text, &edit).unwrap();
    assert!(edited.contains("# top comment"), "{edited}");
    assert!(edited.contains("# role comment"), "{edited}");
    assert!(edited.contains("# keep me"), "{edited}");
    assert!(
        edited.contains("critic = \"deepseek/deepseek-pro\""),
        "{edited}"
    );
    // Everything outside the edited value is byte-identical.
    let strip = |t: &str| t.replace("deepseek/deepseek-pro", "deepseek/deepseek-chat");
    assert_eq!(strip(&edited), text);

    // A second identical edit is a no-op (round-trip stability).
    let again = apply_edit(&edited, &edit).unwrap();
    assert_eq!(again, edited);
}

#[test]
fn unset_removes_only_the_key() {
    let text = "schema_version = 1\ntheme = \"dark\"\n# trailing comment\n";
    let out = apply_unset(text, "theme", LayerId::User, Actor::Cli).unwrap();
    assert!(out.contains("# trailing comment"), "{out}");
    assert!(!out.contains("theme"), "{out}");
}

// ------------------------------------------------------- C7: import stability

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn import_fixture(root: &Path) {
    write(
        &root.join(".config/opencode/opencode.jsonc"),
        "{\n  // a comment\n  \"$schema\": \"x\",\n  \"plugins\": [\"a\",]\n}\n",
    );
    write(
        &root.join(".config/opencode/cli.json"),
        "{\"provider\": {\"deepseek\": {\"options\": {\"baseURL\": \"https://api.deepseek.com\"}}}}\n",
    );
    write(
        &root.join(".local/share/opencode/auth.json"),
        "{\"deepseek\": {\"type\": \"api\", \"key\": \"sk-DO-NOT-READ\"}}\n",
    );
    write(
        &root.join(".claude/settings.json"),
        "{\"theme\": \"dark\", \"enabledPlugins\": {\"x\": true}}\n",
    );
    write(
        &root.join(".codex/config.toml"),
        "model = \"openai/gpt-5.5\"\n[mcp_servers.x]\ncommand = \"x\"\n",
    );
}

#[test]
fn import_dry_run_is_stable_and_complete() {
    let dir = TempDir::new("import");
    import_fixture(dir.path());
    for tool in [
        ImportTool::Opencode,
        ImportTool::ClaudeCode,
        ImportTool::Codex,
    ] {
        let a = import(tool, dir.path()).unwrap();
        let b = import(tool, dir.path()).unwrap();
        assert_eq!(a.render(), b.render(), "{tool:?} dry-run differs");
    }
    let opencode = import(ImportTool::Opencode, dir.path()).unwrap().render();
    assert!(!opencode.contains("sk-DO-NOT-READ"), "{opencode}");
    assert!(opencode.contains("needs-secret-reference"), "{opencode}");
    assert!(opencode.contains("ignored"), "{opencode}");
    assert!(
        opencode.contains("providers.deepseek.endpoint"),
        "{opencode}"
    );
    let codex = import(ImportTool::Codex, dir.path()).unwrap().render();
    assert!(codex.contains("model.roles.policy"), "{codex}");
    assert!(codex.contains("ignored"), "{codex}");
    let claude = import(ImportTool::ClaudeCode, dir.path()).unwrap().render();
    assert!(claude.contains("theme"), "{claude}");
}

#[test]
fn codex_model_without_provider_is_verdict_honestly() {
    let dir = TempDir::new("codex-model");
    write(
        &dir.path().join(".codex/config.toml"),
        "model = \"gpt-6-astra\"\n",
    );
    let diff = import(ImportTool::Codex, dir.path()).unwrap();
    let row = diff
        .rows
        .iter()
        .find(|r| r.source_key == "model")
        .expect("model row");
    assert!(
        matches!(row.verdict, Verdict::Ignored(_)),
        "a bare model cannot map: {:?}",
        row.verdict
    );
    assert!(
        row.apply_value.is_none(),
        "an invalid model must not be writable"
    );
    assert!(diff.writable().is_empty(), "nothing may be applied");

    // The valid `provider/model` shape still maps.
    write(
        &dir.path().join(".codex/config.toml"),
        "model = \"openai/gpt-5.5\"\n",
    );
    let diff = import(ImportTool::Codex, dir.path()).unwrap();
    let row = diff
        .rows
        .iter()
        .find(|r| r.source_key == "model")
        .expect("model row");
    assert!(
        matches!(row.verdict, Verdict::Mapped(_)),
        "{:?}",
        row.verdict
    );
    assert!(row.apply_value.is_some());
}

#[test]
fn importers_share_one_secret_name_predicate() {
    let dir = TempDir::new("import-secret-names");
    write(
        &dir.path().join(".claude/settings.json"),
        "{\"api_key\": \"x\", \"apiKey\": \"x\", \"key\": \"x\", \"password\": \"x\"}\n",
    );
    write(
        &dir.path().join(".codex/config.toml"),
        "api_key = \"x\"\napiKey = \"x\"\nkey = \"x\"\npassword = \"x\"\n",
    );
    write(
        &dir.path().join(".config/opencode/opencode.jsonc"),
        "{\"api_key\": \"x\", \"apiKey\": \"x\", \"key\": \"x\", \"password\": \"x\"}\n",
    );
    for tool in [
        ImportTool::Opencode,
        ImportTool::ClaudeCode,
        ImportTool::Codex,
    ] {
        let diff = import(tool, dir.path()).unwrap();
        for name in ["api_key", "apiKey", "key", "password"] {
            let row = diff
                .rows
                .iter()
                .find(|r| r.source_key == name)
                .unwrap_or_else(|| panic!("{tool:?} dropped source key {name}"));
            assert!(
                matches!(row.verdict, Verdict::NeedsSecretReference(_)),
                "{tool:?} {name}: {:?}",
                row.verdict
            );
        }
        assert!(!diff.render().contains("\"x\""), "{}", diff.render());
    }
}

#[test]
fn strip_jsonc_removes_comments_and_trailing_commas_only_outside_strings() {
    let input = "{\n // line\n \"a\": \"// not a comment\", /* block */\n \"b\": [1, 2,],\n}\n";
    let out = strip_jsonc(input);
    let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["a"], "// not a comment");
    assert_eq!(parsed["b"][1], 2);
}

// ------------------------------------------------------- schema / defaults

#[test]
fn defaults_are_versioned_and_schema_matches_them() {
    let defaults: Settings = telos_core::settings::defaults();
    assert_eq!(
        defaults.schema_version,
        Some(telos_core::settings::SCHEMA_VERSION)
    );
    assert_eq!(defaults.theme, "calm");
    assert_eq!(defaults.rrsi, telos_core::config::RrsiConfig::default());
    let schema = schema_json().expect("schema is generated from the defaults");
    assert_eq!(schema["defaults_version"], 1u64);
    assert_eq!(
        schema_json().expect("schema is deterministic"),
        schema,
        "schema is not deterministic"
    );
    let paths: Vec<&str> = schema["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"model.roles.policy"));
    assert!(paths.contains(&"permissions.default"));
    assert!(paths.contains(&"rrsi.beta0"));
}

#[test]
fn boundary_keys_are_classified() {
    for path in [
        "policy.x",
        "approvals.rules",
        "permissions.default",
        "sandbox.mode",
        "providers.x.endpoint",
        "credentials.a",
    ] {
        assert!(is_boundary(path), "{path}");
    }
    assert!(!is_boundary("theme"));
    let change = config_change(
        "permissions.default",
        Some(&s("guarded")),
        Some(&s("sovereign")),
        LayerId::Project,
        None,
        Actor::Tui,
    );
    assert!(change.receipt.is_some(), "boundary key needs a receipt");
    assert_eq!(change.layer, "project");
    assert_eq!(change.actor, "tui");
}

#[test]
fn flattened_defaults_have_line_provenance() {
    let doc: toml_edit::Document<String> = telos_core::settings::DEFAULT_TOML.parse().unwrap();
    let entries = flatten_document(doc.as_table(), telos_core::settings::DEFAULT_TOML).unwrap();
    assert!(entries.iter().all(|e| e.line.is_some()));
    assert!(entries.iter().any(|e| e.path == "model.roles.policy"));
}

#[test]
fn invalid_type_is_a_hard_error_with_position() {
    let err = parse_layer(LayerId::User, None, "schema_version = 1\ntheme = 3\n")
        .expect_err("wrong type MUST fail");
    assert!(err.line.is_some(), "{err}");
    assert!(!err.message.is_empty());
}

#[test]
fn verdict_rendering_is_stable() {
    assert_eq!(Verdict::Exact.to_string(), "exact");
    assert_eq!(Verdict::Mapped("rule".into()).to_string(), "mapped rule");
    assert_eq!(
        Verdict::NeedsSecretReference("r".into()).to_string(),
        "needs-secret-reference r"
    );
}
