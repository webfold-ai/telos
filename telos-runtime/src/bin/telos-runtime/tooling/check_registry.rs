//! `check_registry` — the static checks are REGISTRATIONS, not edits.
//!
//! Adding a check used to mean three writes in three files: a `GATES` row in
//! `gates.rs`, a code block for the check, and a corrected count wherever the
//! suite's size was stated in prose. That fired twice in one night. The
//! registry below makes the table the only place a check is added, and gives
//! three things the old table did not have:
//!
//!   * **A typed verdict.** [`Verdict`] separates *the check holds* from *the
//!     check refused* from *the check refused for a reason it is not registered
//!     to report*. The old code collapsed the last two into "returned a
//!     non-empty `Vec<String>`", so a check that went red on an unreadable
//!     fixture or a moved file was indistinguishable from one that caught the
//!     seeded defect.
//!   * **An `expect` token.** Every registered check lists the diagnostic
//!     tokens it is allowed to refuse with, and every control names the one its
//!     seeded fixture must produce. A control whose fixture reddens the check
//!     for an unrelated reason is REFUSED, not counted as red-as-required.
//!   * **Derived figures.** `CHECKS.len()` and [`control_count`] are the only
//!     places the suite's size exists; `control_counts` binds every printed
//!     figure in the prose to them, so a figure and its source cannot drift.
//!
//! The count a document states is still a second copy of it, so a check added
//! to this table reds the document that quotes the old number — with the
//! replacement number in the diagnostic. Removing that last edit needs the
//! document to cite `telos-runtime check`'s printed line instead of transcribing it;
//! that is named as a residual, not solved here.
//!
//! Split out of `gates.rs` for line headroom (the 1200-line per-file cap) and
//! because the registrations and the code they register now have to be read
//! together.

use anyhow::Result;
use std::cell::{Cell, RefCell};
use std::path::Path;

use super::control_harness::write;
use super::Gate;

/// What one registered check's run observed.
pub(super) enum Verdict {
    /// No diagnostic: the check holds on this root.
    Holds,
    /// At least one diagnostic carried a registered `expect` token. This is
    /// the only variant that counts as a refusal.
    Refused(Vec<String>),
    /// The check produced diagnostics and **none** of them carried a registered
    /// `expect` token. Not a pass and not a refusal: the check is refusing for
    /// a reason it is not registered to report, which is the state the old
    /// non-empty-vector test could not see.
    Unattributed(Vec<String>),
}

impl Verdict {
    /// Classify one check's diagnostics against its own `expect` set. A
    /// diagnostic is attributed when it carries any registered token.
    pub(super) fn of(check: &Check, diagnostics: Vec<String>) -> Self {
        if diagnostics.is_empty() {
            return Self::Holds;
        }
        let attributed = diagnostics
            .iter()
            .any(|diagnostic| carries(check, diagnostic));
        if attributed {
            Self::Refused(diagnostics)
        } else {
            Self::Unattributed(diagnostics)
        }
    }
}

fn carries(check: &Check, diagnostic: &str) -> bool {
    check.expect.iter().any(|token| diagnostic.contains(token))
}

/// One red-control case of one registered check.
///
/// `label` is the fixture label `run_controls` prints inside
/// `ok   control[…]`; it is refused unless it names the owning check, so a
/// mislabelled case cannot hide behind another check's name. `expect` is the
/// single token the seeded fixture's diagnostic must carry, and it is refused
/// unless it is one of the owning check's own tokens — the per-control token
/// refines the per-check set and may never widen it.
pub(super) enum Control {
    /// A throwaway fixture root that must make the check refuse.
    Fixture {
        label: &'static str,
        expect: &'static str,
        setup: fn(&Path) -> Result<()>,
    },
    /// A route-level control with no fixture: the call must fail, and the
    /// failure must carry `expect`.
    Route {
        label: &'static str,
        expect: &'static str,
        run: fn(&Path) -> Result<()>,
    },
}

impl Control {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Fixture { label, .. } | Self::Route { label, .. } => label,
        }
    }

    pub(super) fn expect(&self) -> &'static str {
        match self {
            Self::Fixture { expect, .. } | Self::Route { expect, .. } => expect,
        }
    }
}

/// One registered check: its name, the tokens it may refuse with, the code it
/// runs, and the controls that must redden it.
pub(super) struct Check {
    pub(super) name: &'static str,
    pub(super) expect: &'static [&'static str],
    pub(super) run: Gate,
    pub(super) controls: &'static [Control],
}

/// Every static check, and the only place one is added.
pub(super) const CHECKS: &[Check] = &[
    Check {
        name: "lockfile",
        expect: &["Cargo.lock is not committed"],
        run: super::check_lockfile,
        controls: &[fixture("lockfile", EXPECT_LOCKFILE, |root| {
            let _ = root;
            Ok(())
        })],
    },
    Check {
        name: "pins",
        expect: &[
            "floating `branch =` dependency",
            "not pinned to a full rev",
            "invalid TOML",
            "cannot read",
            "dependency pin scan failed",
        ],
        run: super::check_pins,
        controls: &[fixture("pins", "floating `branch =` dependency", |root| {
            write(
                &root.join("Cargo.toml"),
                "[package]\nname='x'\n[dependencies]\nreq={git='https://example.invalid/x', branch='main'}\n",
            )
        })],
    },
    Check {
        name: "manifest_truth",
        expect: &[
            "is not a workspace package",
            "invalid TOML",
            "cannot read",
            "package manifest scan failed",
            "workflow scan failed",
            "internal package-flag regex error",
        ],
        run: super::check_manifest_truth,
        controls: &[fixture(
            "manifest_truth",
            "is not a workspace package",
            |root| {
                write(&root.join("Cargo.toml"), "[package]\nname='real'\n")?;
                write(
                    &root.join(".github/workflows/ci.yml"),
                    "cargo check -p ghost\n",
                )
            },
        )],
    },
    Check {
        name: "budget",
        expect: &[
            "lines > ",
            "Rust source scan failed",
            "cannot read",
            // The per-file cap is `MAX_FILE_LINES`, so the control names the
            // failure class rather than the number, which moves with the cap.
            EXPECT_OVER_CAP,
        ],
        run: super::check_budget,
        controls: &[fixture("budget", EXPECT_OVER_CAP, |root| {
            write(
                &root.join("src/big.rs"),
                &format!("{}\n", "// x\n".repeat(super::MAX_FILE_LINES + 1)),
            )
        })],
    },
    Check {
        name: "single_dispatch",
        expect: &[
            "ToolRunner referenced outside",
            "exactly one funnel is allowed",
            "missing the single funnel",
            "run_tool_once funnels are present",
            "run_tool_once is never called",
            "is not called exactly once inside",
            "missing the dispatch host",
            "invalid Rust syntax",
            "Rust source scan failed",
            "cannot read",
        ],
        run: super::check_single_dispatch,
        controls: &[
            fixture("single_dispatch", "ToolRunner referenced outside", |root| {
                write(
                    &root.join("crates/other/src/lib.rs"),
                    "fn f() { ToolRunner::run(&a); }\n",
                )
            }),
            fixture(
                "single_dispatch:second-call-site",
                "exactly one funnel is allowed",
                |root| {
                    write(
                    &root.join(super::DISPATCH_FILE),
                    "fn run_tool_once(a: &A, p: &P) -> R { ToolRunner::run_with_permissions(a, p) }\n\
                     fn scripted() { run_tool_once(a, p); }\n\
                     fn session() { run_tool_once(a, p); }\n\
                     fn bypass() { ToolRunner::run_with_permissions(a, p); }\n",
                )
                },
            ),
            fixture(
                "single_dispatch:no-funnel",
                "missing the single funnel",
                |root| {
                    write(
                    &root.join(super::DISPATCH_FILE),
                    "fn execute(a: &A, p: &P) -> R { ToolRunner::run_with_permissions(a, p) }\n",
                )
                },
            ),
            fixture(
                "single_dispatch:call-moved-out",
                "is not called exactly once inside",
                |root| {
                    write(
                        &root.join(super::DISPATCH_FILE),
                        "fn run_tool_once(a: &A, p: &P) -> R { gate(a) }\n\
                     fn session() { run_tool_once(a, p); }\n\
                     fn bypass(a: &A, p: &P) -> R { ToolRunner::run_with_permissions(a, p) }\n",
                    )
                },
            ),
        ],
    },
    Check {
        name: "docs_paths",
        expect: &[
            "failure #8",
            "documentation scan failed",
            "cannot read",
            DOES_NOT_EXIST,
            "not one level of comma-separated members",
        ],
        run: super::check_docs_paths,
        controls: &[
            fixture("docs_paths", DOES_NOT_EXIST, |root| {
                write(&root.join("docs/a.md"), "see `docs/missing.md`\n")
            }),
            fixture("docs_paths:brace-member", DOES_NOT_EXIST, |root| {
                write(&root.join("crates/agent/src/present.rs"), "")?;
                write(
                    &root.join("docs/a.md"),
                    "see `crates/agent/src/{present,absent}.rs`\n",
                )
            }),
            fixture(
                "docs_paths:brace-malformed",
                "not one level of comma-separated members",
                |root| write(&root.join("docs/a.md"), "see `crates/agent/src/{a,b.rs`\n"),
            ),
            // The form the pre-anchor capture could not see: the closing backtick
            // came after `:99999`, not after the extension, so nothing was matched
            // and this fixture passed silently. `path.rs` is deliberately not
            // created — the absent path is what makes the citation stale, and the
            // `:99999` is what makes it the anchored form. A line number is not
            // checked, so a citation to a *present* path stays green at any line.
            fixture("docs_paths:anchored-stale", DOES_NOT_EXIST, |root| {
                write(
                    &root.join("docs/a.md"),
                    "see `crates/agent/src/path.rs:99999`\n",
                )
            }),
            // Fenced code is inside the citation domain. No other case here cites
            // inside a fence, so a regression that starts skipping fenced blocks —
            // the obvious "false red on a prose example" repair — leaves every other
            // case green; this is the one that catches it. `docs/present.md` is
            // written so the resolvable token is in the domain too and the absent
            // one inside the fence is the only defect the fixture holds.
            fixture("docs_paths:fenced-code", DOES_NOT_EXIST, |root| {
                write(&root.join("docs/present.md"), "# present\n")?;
                write(
                    &root.join("docs/a.md"),
                    "```text\nsee `docs/present.md` and `docs/absent-in-fence.md`\n```\n",
                )
            }),
        ],
    },
    Check {
        name: "rfc_language",
        expect: &[
            "missing RFC 2119/8174 reference",
            "no RFC keyword found",
            "normative document is missing",
            "cannot read",
        ],
        run: super::check_rfc_language,
        controls: &[fixture(
            "rfc_language",
            "missing RFC 2119/8174 reference",
            |root| {
                for relative in super::NORMATIVE_DOCS {
                    write(&root.join(relative), "MUST do the thing\n")?;
                }
                Ok(())
            },
        )],
    },
    Check {
        name: "doc_roles",
        expect: &[
            "neither normative nor marked as evidence",
            "docs scan failed",
            "cannot read",
        ],
        run: super::check_doc_roles,
        controls: &[fixture(
            "doc_roles",
            "neither normative nor marked as evidence",
            |root| {
                write(
                    &root.join("docs/random.md"),
                    "# Random\n\nProse pretending to be a requirement.\n",
                )
            },
        )],
    },
    Check {
        name: "cache_guard",
        expect: &["cache guard", "control(rotation)"],
        run: super::super::cache_guard::check,
        controls: &[Control::Route {
            label: "cache_guard:rotation",
            expect: "control(rotation)",
            run: |root| {
                super::super::cache_guard::run(&[
                    "--root".into(),
                    root.display().to_string(),
                    "--control".into(),
                    "shuffle".into(),
                ])
            },
        }],
    },
    Check {
        name: "proof_register",
        expect: &[
            // Every refusal `proof_register::check` emits names the register,
            // except the source-scan and the unbound-marker shapes below.
            "proof/register.toml",
            "cannot enumerate Rust source",
            "cannot parse Rust source",
            "an `impl` self type",
            EXPECT_PROOF,
        ],
        run: super::super::proof_register::check,
        controls: &[fixture("proof_register", EXPECT_PROOF, |root| {
            write(&root.join("src/x.rs"), "#[pure_core]\nfn x() {}\n")?;
            // The map and the seam are present so the SEEDED defect is what
            // refuses: a seed that reddens for a missing map or a missing seam
            // is refused as "went red for another reason", which is the point of
            // the expect mechanism.
            write(
                &root.join("docs/SEAM-MAP.md"),
                "# Seam map (non-normative)\n\n## `scope`: SCOPE\n",
            )?;
            write(&root.join("proof/register.toml"), &format!("[proof_repo]\nartifact_sha256=\"{}\"\ncommit=\"{}\"\n[[core]]\nfunction=\"x\"\nfile=\"src/x.rs\"\nstatus=\"Aeneas — not extracted\"\nproofs=[]\ncontrols=[\"c1\"]\nartifact_sha256=\"{}\"\nseam=\"scope\"\n", "a".repeat(64), "b".repeat(40), "c".repeat(64)))
        })],
    },
    Check {
        name: "receipt_fields",
        expect: &[
            "docs/RECEIPTS.md",
            "internal receipt regex error",
            "schema block missing required field",
        ],
        run: super::check_receipt_fields,
        controls: &[fixture(
            "receipt_fields",
            "schema block missing required field",
            |root| {
                write(
                    &root.join("docs/RECEIPTS.md"),
                    "```json\n{\"round\":7}\n```\n",
                )
            },
        )],
    },
    Check {
        name: "suite_freeze",
        expect: &["cannot read", "suite.json", "task", "split", MISSING_TASKS],
        run: super::check_suite_freeze,
        controls: &[fixture("suite_freeze", MISSING_TASKS, |root| {
            write(&root.join("domains/evolve/suite.json"), "{}\n")
        })],
    },
    Check {
        name: "test_counts",
        expect: &[
            "scripts/test-counts.json",
            "no frozen `#[test]` count",
            MOD_DECLARATIONS,
        ],
        run: super::test_counts::check,
        controls: &[fixture(
            "test_counts:dropped-mod",
            MOD_DECLARATIONS,
            |root| {
                write(&root.join("crates/p/Cargo.toml"), "[package]\n")?;
                write(
                &root.join(super::test_counts::TEST_COUNT_MANIFEST),
                &format!("{{\"schema\":\"{}\",\"targets\":{{\"p/t\":{{\"root\":\"crates/p/tests/t.rs\",\"tests\":3,\"wiring\":1}}}}}}\n", super::test_counts::TEST_COUNT_SCHEMA),
            )?;
                write(
                    &root.join("crates/p/tests/t.rs"),
                    "#[test]\nfn root_one() {}\n",
                )?;
                write(
                    &root.join("crates/p/tests/t/child.rs"),
                    "#[test]\nfn a() {}\n#[test]\nfn b() {}\n",
                )
            },
        )],
    },
    Check {
        name: "control_counts",
        expect: &[
            // This check now binds two populations — the control catalogue's
            // split and the registry's own figures — so its `expect` set spans
            // both refusal shapes or a legitimate figure drift is reported as an
            // unattributed one.
            "control_catalog.json",
            "control split can be bound",
            "executable",
            "the catalogue is the source of truth",
            "the registry is the source of truth",
            "the enforcement map states no static",
        ],
        run: super::control_counts::check,
        controls: &[super::control_counts::SEEDED],
    },
    Check {
        name: "test_count_figures",
        expect: &[
            "scripts/test-counts.json",
            "manifest figure can be bound",
            "targets",
            "the manifest is the source of truth",
        ],
        run: super::test_count_figures::check,
        controls: &[super::test_count_figures::SEEDED],
    },
];

const EXPECT_LOCKFILE: &str = "Cargo.lock is not committed";
const EXPECT_OVER_CAP: &str = "failure #12";
const DOES_NOT_EXIST: &str = "does not exist under the repository root";
const EXPECT_PROOF: &str = "is not extracted and MUST carry artifact_sha256";
const MISSING_TASKS: &str = "missing tasks directory";
const MOD_DECLARATIONS: &str = "`mod` declarations";

const fn fixture(
    label: &'static str,
    expect: &'static str,
    setup: fn(&Path) -> Result<()>,
) -> Control {
    Control::Fixture {
        label,
        expect,
        setup,
    }
}

/// The registry's own size, derived: the checks it holds, the seeded fixture
/// cases those checks own, and the route-level cases that have no fixture. The
/// last two are separate populations because the prose quotes the seeded count
/// (`N seeded cases`) and the rotation case was never one of them. No figure is
/// transcribed anywhere.
pub(super) fn figures() -> (usize, usize, usize) {
    let (seeded, routes) = CHECKS.iter().flat_map(|check| check.controls.iter()).fold(
        (0, 0),
        |(seeded, routes), control| match control {
            Control::Fixture { .. } => (seeded + 1, routes),
            Control::Route { .. } => (seeded, routes + 1),
        },
    );
    (CHECKS.len(), seeded, routes)
}

/// Every defect of the registry itself, as `(owning check, diagnostic)`.
///
/// These are refusals, not notes: a check with no control is the
/// unregistered-control failure, and an empty or unwitnessed `expect` token is
/// a control that cannot be attributed to the defect it seeds. Both are read by
/// `check`, so `telos-runtime check` is red on a malformed registration and not only
/// `telos-runtime check --controls`.
pub(super) fn registration_problems() -> Vec<(&'static str, String)> {
    let mut problems = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for check in CHECKS {
        if !seen.insert(check.name) {
            problems.push((check.name, "registered twice".to_owned()));
        }
        if check.expect.is_empty() {
            problems.push((
                check.name,
                "registers no expected-diagnostic token".to_owned(),
            ));
        }
        if check.controls.is_empty() {
            problems.push((
                check.name,
                "registers no control; a check that nothing reddens is a note, not a check"
                    .to_owned(),
            ));
        }
        for control in check.controls {
            let label = control.label();
            if !label.starts_with(check.name) {
                problems.push((
                    check.name,
                    format!("control `{label}` is not labelled with its own check"),
                ));
            }
            let expect = control.expect();
            if expect.is_empty() {
                problems.push((
                    check.name,
                    format!("control `{label}` carries no expected-diagnostic token"),
                ));
            } else if !check.expect.contains(&expect) {
                problems.push((
                    check.name,
                    format!(
                        "control `{label}` expects `{expect}`, which is not one of the check's \
                         own tokens: a control may narrow the set and never widen it"
                    ),
                ));
            }
        }
    }
    problems
}

thread_local! {
    /// The gate the fixture arm is currently driving, so `teed_gate` can be
    /// handed to `control_harness::control_red` as a bare `fn` pointer and the
    /// observed diagnostics survive that call.
    static ACTIVE_GATE: Cell<Option<Gate>> = const { Cell::new(None) };
    /// What `teed_gate` last returned, for the `expect` match.
    static LAST_DIAGNOSTICS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `control_harness::control_red` returns `Result<()>` and drops the
/// diagnostics it saw; `control_harness.rs` is not this row's file. This
/// adapter is the whole gate, so the observed diagnostics are teed up on the
/// same single fixture pass and read by [`teed`].
pub(super) fn teed_gate(root: &Path) -> Vec<String> {
    let gate = ACTIVE_GATE
        .with(|slot| slot.get())
        .expect("ACTIVE_GATE is set by the caller");
    let observed = gate(root);
    LAST_DIAGNOSTICS.with(|slot| slot.replace(observed.clone()));
    observed
}

pub(super) fn arm(gate: Gate) {
    ACTIVE_GATE.with(|slot| slot.set(Some(gate)));
}

pub(super) fn disarm() {
    ACTIVE_GATE.with(|slot| slot.set(None));
}

/// What the teed pass observed, and what the owning check makes of it.
pub(super) fn teed(check: &Check) -> Verdict {
    let observed = LAST_DIAGNOSTICS.with(|slot| std::mem::take(&mut *slot.borrow_mut()));
    Verdict::of(check, observed)
}
