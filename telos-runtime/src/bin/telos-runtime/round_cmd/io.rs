//! I/O helpers split out of `round_cmd.rs` at the 1200-line cap.
use super::*;

pub(super) fn read_trials(out_dir: &Path) -> anyhow::Result<ArmRows> {
    let mut rows: Vec<(String, u64, Value)> = Vec::new();
    let mut tasks: Vec<PathBuf> = fs::read_dir(out_dir)
        .with_context(|| format!("read {}", out_dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    tasks.sort();
    for task in tasks {
        let id = task
            .file_name()
            .and_then(|name| name.to_str())
            .context("non-UTF8 task directory name")?
            .to_string();
        // The arm's layout is `<task>/trial_<n>/result.json`, so the row is two
        // levels down: the trial directory carries the retained patch and the
        // transcript beside the row.
        let mut trials: Vec<PathBuf> = fs::read_dir(&task)
            .with_context(|| format!("read {}", task.display()))?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter_map(|trial_dir| {
                let row = trial_dir.join("result.json");
                row.is_file().then_some(row)
            })
            .collect();
        trials.sort();
        for path in trials {
            let value: Value = serde_json::from_slice(
                &fs::read(&path).with_context(|| format!("read {}", path.display()))?,
            )
            .with_context(|| format!("parse {}", path.display()))?;
            let index = value["trial"]
                .as_u64()
                .context("result.json carries no trial index")?;
            rows.push((id.clone(), index, value));
        }
    }
    rows.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let mut out = ArmRows {
        durations_us: Vec::with_capacity(rows.len()),
        tool_calls: Vec::with_capacity(rows.len()),
        ..ArmRows::default()
    };
    let trials = rows
        .iter()
        .map(|(id, index, value)| {
            let terminal = match value["terminal"].as_str().unwrap_or_default() {
                "completed" => Terminal::Completed,
                "ceiling" => Terminal::Ceiling,
                "agent_error" => Terminal::AgentError,
                "infra" => Terminal::Infra,
                other => bail!("result.json carries an unknown terminal {other:?}"),
            };
            let graded = value["graded"].as_bool();
            let s = value["reward_millionths"].as_u64().unwrap_or(0) as f64 / 1_000_000.0;
            // One clock read per trial, in microseconds: the same measurement as the
            // row's `wall_ms`, never derived from it.
            out.durations_us
                .push(value["wall_ms"].as_u64().unwrap_or(0) * 1_000);
            out.tool_calls.push(value["tool_calls"].as_u64());
            Ok(Trial::new(
                format!("{id}/trial_{index}"),
                "default",
                graded,
                terminal,
                BTreeMap::new(),
                // No per-trial usage is recorded by this arm. `None` is the
                // measurement; `Some(0)` would claim a trial that spent no tokens.
                None,
                s,
                1,
            ))
        })
        .collect::<anyhow::Result<Vec<Trial>>>()?;
    out.trials = trials;
    Ok(out)
}

/// `(S, missing)` from the arm's own `eval.json`, both `None` when it carries neither.
pub(super) fn read_summary(out_dir: &Path) -> anyhow::Result<(Option<f64>, Option<usize>)> {
    let path = out_dir.join("eval.json");
    let value: Value = serde_json::from_slice(
        &fs::read(&path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("parse {}", path.display()))?;
    Ok((
        value["S"].as_f64(),
        value["missing"].as_u64().map(|n| n as usize),
    ))
}

/// The canonical bytes over the task ids and their tree digests, in sorted order, so
/// two arms with the same membership and the same task bytes share an `inputs_hash`
/// and any other pair does not.
pub(super) fn task_digest_bytes(suite_dir: &Path) -> anyhow::Result<Vec<u8>> {
    let tasks_dir = suite_dir.join("tasks");
    let mut ids: Vec<PathBuf> = fs::read_dir(&tasks_dir)
        .with_context(|| format!("read {}", tasks_dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    ids.sort();
    let mut bytes = Vec::new();
    for task in ids {
        let id = task
            .file_name()
            .and_then(|name| name.to_str())
            .context("non-UTF8 task directory name")?;
        bytes.extend_from_slice(id.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(
            crate::evaluation::suite::hash_tree(&task)
                .with_context(|| format!("digest {}", task.display()))?
                .as_bytes(),
        );
        bytes.push(0);
    }
    Ok(bytes)
}

// ═══════════════════════════════════════════════════════════════════
// receipts
// ═══════════════════════════════════════════════════════════════════

/// Write one receipt per evaluated candidate and return its path.
///
/// The hashed core is the round, the candidate variant, the candidate's own edit
/// digest standing in for a candidate commit (no task in this wave commits a
/// candidate worktree, so the `commit` slot carries the diff it would commit), the
/// arm's task digest, the raw per-trial rewards and the raw per-trial token counts.
/// Everything else is additive presentation and leaves the core's hash byte-stable
/// (`docs/RECEIPTS.md`).
pub(super) fn write_receipt(
    dir: &Path,
    cursor: i64,
    candidate: &Evaluated,
    reading: &Reading,
    fold: &Fold,
    selection: &Selection,
) -> anyhow::Result<PathBuf> {
    use telos_agent::orchestrate::receipt::{
        CensoredSplit, Endpoints, Receipt, ReceiptCore, TerminalMix,
    };

    let rewards = canonical_rows(&candidate.arm.rows.trials, |trial| {
        format!("{}={}", trial.id, reward_millionths(trial))
    });
    // No per-trial token count exists, so every row reads `absent` and the hash
    // covers that fact rather than an empty list.
    let tokens = canonical_rows(&candidate.arm.rows.trials, |trial| {
        format!("{}=absent", trial.id)
    });
    let digest = telos_core::store::sha256_hex(candidate.proposal.diff.as_bytes());
    let core = ReceiptCore {
        round: cursor.unsigned_abs(),
        variant: format!(
            "{}:{}",
            candidate.proposal.slot, candidate.proposal.component
        ),
        commit: format!("sha256:diff-{}", digest),
        inputs_hash: format!("sha256:{}", candidate.arm.inputs_hash),
        samples_hash: format!(
            "sha256:{}",
            telos_core::store::sha256_hex(rewards.as_bytes())
        ),
        tokens_hash: format!(
            "sha256:{}",
            telos_core::store::sha256_hex(tokens.as_bytes())
        ),
    };
    let mut receipt = Receipt::new(core);
    receipt.m_candidates = Some(selection.m_candidates);
    receipt.delta_family = Some(telos_agent::orchestrate::receipt::CanonicalF64::new(
        selection.delta_family,
    ));
    // No component census exists, so `fired` stays empty and `unexercised` names what
    // the round could not observe. An empty `unexercised` would claim full exposure.
    receipt.fired = BTreeMap::new();
    receipt.unexercised = fold.unexercised.clone();
    receipt.endpoints = Some(Endpoints {
        correctness_rate: reading.correctness,
        terminal_mix: TerminalMix::from(reading.completion),
        ceiling_hits: reading.completion.ceiling as u64,
        // An empty sample is `None` at the reading and absent here: `0` would read as
        // an instant trial, which is the best possible value on both bounds.
        p90_wall_us: reading.p90_duration_us.unwrap_or(0),
        tool_calls_median: reading.median_tool_calls.unwrap_or(0),
    });
    // The two bounds above are `u64` on the wire with no absent variant, so the
    // summary carries whether they were measured at all.
    let latency_census = match (reading.p90_duration_us, reading.median_tool_calls) {
        (Some(p90), Some(median)) => Some(format!("observed: p90={p90}us, median_tool_calls={median}")),
        (p90, median) => Some(format!(
            "absent: p90_duration_us={}, median_tool_calls={}; the receipt's endpoint zeros for an              unmeasured bound are the wire type's default and are NOT a measurement",
            p90.map_or("absent".to_string(), |v| v.to_string()),
            median.map_or("absent".to_string(), |v| v.to_string()),
        )),
    };
    receipt.censored = Some(CensoredSplit::from(reading.censored));
    // `served_model` and `usage_semantics` are left absent: this process holds no
    // served-model attestation and no usage figure, exactly as the arm's own
    // `eval.json` refuses both.
    receipt.strata = BTreeMap::new();

    // The hash-chain entry, over the core only, before any additive field is attached.
    let receipt_hash = receipt.receipt_hash();
    let mut value = serde_json::to_value(&receipt).context("encode the receipt")?;
    // The round's own decision fields. They are additive: the receipt's hashed core is
    // unchanged by them, and `readjudicate` (W08-T3) recomputes `S`/`C` from the raw
    // samples above rather than trusting these.
    let object = value.as_object_mut().context("a receipt is an object")?;
    object.insert("receipt_hash".into(), json!(receipt_hash));
    object.insert("schema".into(), json!("intent.receipt/1"));
    object.insert("split".into(), json!(candidate.arm.split.as_str()));
    object.insert("variant_slot".into(), json!(candidate.proposal.slot));
    object.insert(
        "ring".into(),
        json!(format!("{:?}", candidate.proposal.ring)),
    );
    object.insert("edit_budget_b_t".into(), json!(candidate.proposal.budget));
    object.insert("edit_size".into(), json!(candidate.proposal.size()));
    object.insert("critic_veto".into(), json!(candidate.review.veto));
    object.insert("S".into(), json!(reading.s));
    object.insert("S_incumbent".into(), json!(fold.s_incumbent));
    object.insert("delta_S".into(), json!(fold.delta_s));
    object.insert(
        "delta_C".into(),
        // An unbounded `ΔC` is `None` at the fold, so it is absent here rather than a
        // zero-width interval that would read as "no cost".
        fold.delta_c.map(interval_json).unwrap_or(Value::Null),
    );
    object.insert("floor".into(), json!(fold.s.map(|s| s - fold.delta_family)));
    object.insert(
        "rule_fired".into(),
        json!(match &fold.outcome {
            Outcome::Admissible => "every arm of the fold passed".to_string(),
            Outcome::Refused(reason) => format!("{}: {}", reason.gate().label(), reason.reason()),
        }),
    );
    object.insert("held_out_feeds_selection".into(), json!(false));
    // The exposure census this arm could not produce, named rather than left to a
    // reader's inference from an absent `fired` — the same refusal the suite arm
    // writes into its own `eval.json` contract fields.
    object.insert(
        "fired_census".into(),
        json!(
            "absent: this arm records no per-component execution census, so `fired` is \
               omitted and every touched component is reported unexercised (D11); an empty \
               census would read as full exposure"
        ),
    );
    object.insert(
        "latency_census".into(),
        json!(latency_census.unwrap_or_else(|| "absent: the arm recorded no trial".to_string())),
    );
    object.insert(
        "usage_census".into(),
        json!(
            "absent: no per-trial token count is recorded and no price is attached, so \
               `tokens_hash` covers an explicit `absent` per trial, `usage_semantics` and \
               `strata` are omitted, and `C` is unknown rather than zero (D2, D14)"
        ),
    );
    let path = dir.join(format!(
        "round-{cursor}-slot{:02}-{}.json",
        candidate.proposal.slot, candidate.proposal.component
    ));
    fs::write(
        &path,
        serde_json::to_vec_pretty(&value).context("encode the receipt")?,
    )
    .with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}

/// `trial.s` back in the millionths unit the arm recorded it in, so a receipt's
/// `samples_hash` is over the raw sample rather than over a float re-rounding.
pub(super) fn reward_millionths(trial: &Trial) -> u64 {
    (trial.s * 1_000_000.0).round() as u64
}

/// `id=value\n` per row in the arm's canonical order: the bytes two hashes cover.
pub(super) fn canonical_rows(trials: &[Trial], render: impl Fn(&Trial) -> String) -> String {
    let mut out = String::new();
    for trial in trials {
        out.push_str(&render(trial));
        out.push('\n');
    }
    out
}

// ═══════════════════════════════════════════════════════════════════
// shared helpers
// ═══════════════════════════════════════════════════════════════════

/// `ΔC` as JSON. `Interval` carries no serde derive, so the three fields it owns are
/// rendered here rather than through a parallel type that could drift from it.
pub(super) fn interval_json(interval: telos_core::selection::Interval) -> Value {
    json!({
        "lo": interval.lo,
        "hi": interval.hi,
        "cost_unknown": interval.cost_unknown,
    })
}

/// Move the round's stage cursor forward, refusing a stage that is not the next one.
///
/// The walk is [`RoundState`]'s own: a driver that called the stage functions in order
/// without advancing would run the round without the state that orders it.
pub(super) fn advance(state: &mut RoundState<JsonlStore>, from: Stage, want: Stage) -> Stage {
    debug_assert_eq!(state.stage(), from, "the driver advanced out of order");
    assert!(state.advance(), "{want:?} follows {from:?}");
    debug_assert_eq!(
        state.stage(),
        want,
        "advance lands on the next declared stage"
    );
    want
}

/// The analyst's finding, as the proposer reads it.
pub(super) fn diagnosis(untried: &[String]) -> telos_core::round::analyst::Diagnosis {
    telos_core::round::analyst::Diagnosis {
        untried: untried.to_vec(),
    }
}

/// The evolve population and the held-out population, disjoint by construction.
///
/// The held-out ids came from argv, so the partition was declared before the round
/// opened. Ids outside the suite are refused by name rather than dropped: a silently
/// ignored id would shrink the held-out set and read as a smaller readout.
pub(super) fn partition(
    suite: &Path,
    held_out: Option<&str>,
) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let mut held: Vec<String> = Vec::new();
    if let Some(raw) = held_out {
        for id in raw.split(',').map(str::trim).filter(|id| !id.is_empty()) {
            if !suite.join("tasks").join(id).is_dir() {
                bail!(
                    "--held-out names {id:?}, which is not a task in {}",
                    suite.display()
                );
            }
            if !held.iter().any(|seen| seen == id) {
                held.push(id.to_string());
            }
        }
    }
    let mut evolve: Vec<String> = fs::read_dir(suite.join("tasks"))
        .with_context(|| format!("read {}", suite.join("tasks").display()))?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_type()
                .ok()
                .filter(|ty| ty.is_dir())
                .and_then(|_| entry.file_name().into_string().ok())
        })
        .filter(|id| !held.iter().any(|seen| seen == id))
        .collect();
    evolve.sort();
    if evolve.is_empty() {
        bail!(
            "every task in {} is declared held-out, so the evolve split is empty",
            suite.display()
        );
    }
    Ok((evolve, held))
}

/// Where the held-out declaration lives, recorded so a reader sees it was declared.
pub(super) fn held_out_declaration(raw: Option<&str>, held: &[String]) -> String {
    match raw {
        Some(_) => format!("argv --held-out {}", held.join(",")),
        None => "not declared: no --held-out ids on this invocation".to_string(),
    }
}

/// One `<slot>.diff` file per candidate slot: the host's rendered model draft.
///
/// The round does not run a proposer model, so a slot with no draft file stays empty
/// and the critic refuses it as `no_op` by name — a draft that tests nothing is not a
/// candidate. Reading the diff from disk keeps the model boundary where the prompts
/// put it (`telos_core::round::prompts`) instead of inside a selection routine.
pub(super) fn draft_diff(drafts: Option<&str>, slot: usize) -> Option<String> {
    let dir = PathBuf::from(drafts?);
    let path = dir.join(format!("{slot}.diff"));
    fs::read_to_string(path).ok()
}

/// `L_t`'s round count: the next cursor of a run that appended one record per round.
pub(super) fn count_rounds<S: HistoryStore>(history: &History<S>) -> usize {
    history
        .records()
        .iter()
        .map(|record| record.t)
        .max()
        .map_or(0, |t| (t + 1) as usize)
}

/// A recursive copy preserving the executable bit, so a task's `verify.sh` stays
/// gradeable in the materialised subset.
pub(super) fn copy_tree(source: &Path, target: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(target).with_context(|| format!("create {}", target.display()))?;
    for entry in fs::read_dir(source).with_context(|| format!("read {}", source.display()))? {
        let entry = entry?;
        let path = entry.path();
        let destination = target.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_tree(&path, &destination)?;
            continue;
        }
        let mode = entry.metadata()?.permissions().mode();
        fs::copy(&path, &destination)
            .with_context(|| format!("copy {} to {}", path.display(), destination.display()))?;
        fs::set_permissions(&destination, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}
