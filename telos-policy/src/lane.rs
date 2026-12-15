//! The ScientistTwo lane shapes as typed policy (Orca item 308).
//!
//! arXiv:2609.19644 section 5 lifts twelve patterns. The hook already enforces
//! the two text-level ones (R-X: a brief's loops are a number, and the critic's
//! verdict is three-way - see `docs/OWNER-FLOORS.md`). This module types the
//! ones that are policy rather than hook enforcement, so a lane's brief and
//! its receipts can be checked as data instead of prose:
//!
//! * P1 [`Stage`] - `stage(candidate, critic, refine, max_rounds)` with
//!   `max_rounds` REQUIRED at the type level.
//! * P2 [`VerdictBudget`] - the three-way verdict with a countdown that closes
//!   the work at zero instead of tinkering forever.
//! * P3 [`LaneBrief`] - subset-first as the DEFAULT brief shape.
//! * P4 [`evolve`] - the Evolver pad: read ALL traces, pad with unevaluated
//!   seeds so the next round cannot collapse into the early optimum.
//! * P5/P6 [`adopt`], [`check_ablation`] - a fix is adopted only on a measured
//!   strict improvement, and a multi-component change carries its breakdown.
//! * P9 [`audit_doc_lane`] - reference verification (no unsourced citation)
//!   and method-code alignment on a doc lane.
//! * P8 [`meta_review`] - the item-level review that can send the work back to
//!   the idea and re-run the downstream stages.
//!
//! Every type here is pure: no I/O, no clock, no network, no git. A receipt is
//! therefore replayable, and the caller supplies the world (a commit's tree, a
//! trace, a measurement) as data.

use std::fmt;
use std::num::NonZeroU32;

/// The critic's three-way answer at one round of a stage.
///
/// The middle outcome is first-class: `Refine` is "potential, needs
/// engineering", and it always carries the feedback the next round starts
/// from. `Discard` is explicit - the paper's `None` - and always carries a
/// reason, so a discarded trace is still readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoundVerdict {
    /// The candidate is good enough: stop and keep it.
    Accept,
    /// Improve the candidate and criticise it again, if rounds remain.
    Refine { feedback: String },
    /// The candidate is substantially worse: stop and keep nothing.
    Discard { reason: String },
}

impl RoundVerdict {
    pub fn accept() -> Self {
        Self::Accept
    }

    pub fn refine(feedback: impl Into<String>) -> Self {
        Self::Refine {
            feedback: feedback.into(),
        }
    }

    pub fn discard(reason: impl Into<String>) -> Self {
        Self::Discard {
            reason: reason.into(),
        }
    }

    /// The word a receipt and a review use for this verdict.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Refine { .. } => "refine",
            Self::Discard { .. } => "discard",
        }
    }
}

impl fmt::Display for RoundVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accept => f.write_str("accept"),
            Self::Refine { feedback } => write!(f, "refine ({feedback})"),
            Self::Discard { reason } => write!(f, "discard ({reason})"),
        }
    }
}

/// One round of a stage: its number (1-based) and the verdict it produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundRecord {
    pub round: u32,
    pub verdict: RoundVerdict,
}

impl RoundRecord {
    /// The verdict's word, for a receipt that names every round.
    pub fn label(&self) -> &'static str {
        self.verdict.label()
    }
}

/// What a stage returns: every round's verdict, the surviving candidate (if
/// any), and whether the budget - not the critic - ended the loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageReceipt<C> {
    pub rounds: Vec<RoundRecord>,
    pub candidate: Option<C>,
    pub exhausted: bool,
}

impl<C> StageReceipt<C> {
    /// The verdict word of every round, in order: the receipt names each one.
    pub fn verdicts(&self) -> Vec<&'static str> {
        self.rounds.iter().map(RoundRecord::label).collect()
    }

    /// The critic accepted the candidate.
    pub fn accepted(&self) -> bool {
        !self.exhausted && self.candidate.is_some()
    }
}

/// `stage(candidate, critic, refine, max_rounds)`: the one loop shape.
///
/// The bound is part of the type, not a convention: there is no `Default` and
/// the only constructor takes a [`NonZeroU32`], so a stage call without a
/// budget does not compile. A zero budget is not a stage either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage<C> {
    candidate: C,
    max_rounds: NonZeroU32,
}

impl<C> Stage<C> {
    /// The only constructor: a candidate AND its budget.
    ///
    /// ```
    /// use std::num::NonZeroU32;
    /// use telos_policy::lane::Stage;
    ///
    /// let stage = Stage::new("candidate", NonZeroU32::new(3).unwrap());
    /// assert_eq!(stage.max_rounds(), 3);
    /// ```
    ///
    /// Without `max_rounds` it does not compile:
    ///
    /// ```compile_fail
    /// use telos_policy::lane::Stage;
    /// let _ = Stage::new("candidate");
    /// ```
    ///
    /// A bare count is not a budget:
    ///
    /// ```compile_fail
    /// use telos_policy::lane::Stage;
    /// let _ = Stage::new("candidate", 3);
    /// ```
    pub fn new(candidate: C, max_rounds: NonZeroU32) -> Self {
        Self {
            candidate,
            max_rounds,
        }
    }

    pub fn max_rounds(&self) -> u32 {
        self.max_rounds.get()
    }

    /// Run the loop: criticise, then accept, discard, or refine while rounds
    /// remain. `refine` is never called after the last round - the budget is
    /// the number of critic calls, so the loop stops AT the budget.
    pub fn run<K, R>(self, mut critic: K, mut refine: R) -> StageReceipt<C>
    where
        K: FnMut(&C, u32) -> RoundVerdict,
        R: FnMut(C, &str) -> C,
    {
        let max = self.max_rounds.get();
        let mut candidate = self.candidate;
        let mut rounds = Vec::new();
        for round in 1..=max {
            let verdict = critic(&candidate, round);
            let last = round == max;
            rounds.push(RoundRecord {
                round,
                verdict: verdict.clone(),
            });
            match verdict {
                RoundVerdict::Accept => {
                    return StageReceipt {
                        rounds,
                        candidate: Some(candidate),
                        exhausted: false,
                    };
                }
                RoundVerdict::Discard { .. } => {
                    return StageReceipt {
                        rounds,
                        candidate: None,
                        exhausted: false,
                    };
                }
                RoundVerdict::Refine { feedback } => {
                    if last {
                        return StageReceipt {
                            rounds,
                            candidate: None,
                            exhausted: true,
                        };
                    }
                    candidate = refine(candidate, &feedback);
                }
            }
        }
        StageReceipt {
            rounds,
            candidate: None,
            exhausted: true,
        }
    }
}

/// What spending a verdict did to the budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BudgetOutcome {
    /// The critic accepted: the loop ends with the work kept.
    Accepted,
    /// The critic asked for another round and the budget has one.
    Refined { rounds_left: u32 },
    /// The work is closed - discarded by the critic, or the budget ran out -
    /// and its trace is kept.
    Closed { reason: String, exhausted: bool },
}

/// The three-way verdict's budget, counting DOWN across re-reviews of the
/// same work. At zero the work is closed with its trace kept; it is never
/// re-opened for another round without a new item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerdictBudget {
    rounds_total: u32,
    rounds_left: u32,
}

impl VerdictBudget {
    pub fn new(rounds_total: NonZeroU32) -> Self {
        Self {
            rounds_total: rounds_total.get(),
            rounds_left: rounds_total.get(),
        }
    }

    pub fn rounds_total(&self) -> u32 {
        self.rounds_total
    }

    pub fn rounds_left(&self) -> u32 {
        self.rounds_left
    }

    pub fn rounds_used(&self) -> u32 {
        self.rounds_total - self.rounds_left
    }

    /// Spend one verdict. A `Refine` from the last remaining round closes the
    /// work: the round it asked for cannot be granted.
    pub fn adjudicate(&mut self, verdict: &RoundVerdict) -> BudgetOutcome {
        match verdict {
            RoundVerdict::Accept => BudgetOutcome::Accepted,
            RoundVerdict::Discard { reason } => BudgetOutcome::Closed {
                reason: reason.clone(),
                exhausted: false,
            },
            RoundVerdict::Refine { feedback } => {
                if self.rounds_left <= 1 {
                    self.rounds_left = 0;
                    BudgetOutcome::Closed {
                        reason: format!("rounds exhausted after: {feedback}"),
                        exhausted: true,
                    }
                } else {
                    self.rounds_left -= 1;
                    BudgetOutcome::Refined {
                        rounds_left: self.rounds_left,
                    }
                }
            }
        }
    }
}

/// A citation in a doc lane. Reference verification needs BOTH a source and
/// the date it was read: a citation with neither is the hallucination the
/// audit exists to catch, and one with a source but no read date is unread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub text: String,
    pub source: Option<String>,
    pub read_date: Option<String>,
}

impl Citation {
    pub fn new(
        text: impl Into<String>,
        source: Option<impl Into<String>>,
        read_date: Option<impl Into<String>>,
    ) -> Self {
        Self {
            text: text.into(),
            source: source.map(Into::into),
            read_date: read_date.map(Into::into),
        }
    }
}

/// A claim about code: a path and a symbol the document says is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeClaim {
    pub path: String,
    pub symbol: String,
}

impl CodeClaim {
    pub fn new(path: impl Into<String>, symbol: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            symbol: symbol.into(),
        }
    }
}

/// A document lane's auditable surface: what it cites and what code it says
/// it describes.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DocLane {
    pub citations: Vec<Citation>,
    /// The commit the document describes. A document about code that does not
    /// name its commit cannot be aligned against anything.
    pub method_commit: Option<String>,
    pub code_claims: Vec<CodeClaim>,
}

/// One reason a doc lane is not yet auditable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocFinding {
    UnsourcedCitation { text: String },
    UnreadCitation { text: String },
    MissingMethodCommit,
    UnalignedCodeClaim { path: String, symbol: String },
}

/// The four-part audit's document half: reference verification and
/// method-code alignment. `tree` answers "does `path` exist at the described
/// commit and contain `symbol`"; the policy does no git I/O itself.
pub fn audit_doc_lane(doc: &DocLane, tree: &dyn Fn(&str, &str) -> bool) -> Vec<DocFinding> {
    let mut findings = Vec::new();
    for citation in &doc.citations {
        let sourced = citation
            .source
            .as_deref()
            .is_some_and(|source| !source.trim().is_empty());
        if !sourced {
            findings.push(DocFinding::UnsourcedCitation {
                text: citation.text.clone(),
            });
            continue;
        }
        let read = citation
            .read_date
            .as_deref()
            .is_some_and(|date| !date.trim().is_empty());
        if !read {
            findings.push(DocFinding::UnreadCitation {
                text: citation.text.clone(),
            });
        }
    }
    match doc.method_commit.as_deref() {
        Some(commit) if !commit.trim().is_empty() => {
            for claim in &doc.code_claims {
                if !tree(&claim.path, &claim.symbol) {
                    findings.push(DocFinding::UnalignedCodeClaim {
                        path: claim.path.clone(),
                        symbol: claim.symbol.clone(),
                    });
                }
            }
        }
        _ => findings.push(DocFinding::MissingMethodCommit),
    }
    findings
}

/// The default lane brief's shape. Every field is required except where the
/// lane is explicitly not applicable - and then it says so, in the field,
/// rather than leaving it silent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneBrief {
    pub item: String,
    /// Required by the type, and by R-X in the written text.
    pub max_rounds: NonZeroU32,
    /// The incumbent reproduced on a measured subset BEFORE any new idea, or
    /// an explicit `not applicable - <why>`.
    pub subset_receipt: Option<String>,
    /// The current best and its measurement, which a fix must beat strictly.
    pub current_best: Option<String>,
    /// The components this lane changes: each needs an ablation row.
    pub components: Vec<String>,
    pub ablation_rows: Vec<String>,
    pub doc_lane: bool,
    pub citations: Vec<Citation>,
    pub method_commit: Option<String>,
}

/// One gap in a lane brief.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BriefDefect {
    MissingSubsetReceipt,
    MissingCurrentBest,
    MissingAblationRow { component: String },
    MissingMethodCommit,
    UnsourcedCitation { text: String },
    UnreadCitation { text: String },
}

/// Check the default brief shape. `max_rounds` is already guaranteed by the
/// type, so it cannot be a defect here.
pub fn check_brief(brief: &LaneBrief) -> Vec<BriefDefect> {
    let mut defects = Vec::new();
    if brief
        .subset_receipt
        .as_deref()
        .is_none_or(|receipt| receipt.trim().is_empty())
    {
        defects.push(BriefDefect::MissingSubsetReceipt);
    }
    if brief
        .current_best
        .as_deref()
        .is_none_or(|best| best.trim().is_empty())
    {
        defects.push(BriefDefect::MissingCurrentBest);
    }
    for component in &brief.components {
        if !brief.ablation_rows.iter().any(|row| row == component) {
            defects.push(BriefDefect::MissingAblationRow {
                component: component.clone(),
            });
        }
    }
    if brief.doc_lane {
        if brief
            .method_commit
            .as_deref()
            .is_none_or(|commit| commit.trim().is_empty())
        {
            defects.push(BriefDefect::MissingMethodCommit);
        }
        for citation in &brief.citations {
            if citation
                .source
                .as_deref()
                .is_none_or(|source| source.trim().is_empty())
            {
                defects.push(BriefDefect::UnsourcedCitation {
                    text: citation.text.clone(),
                });
            } else if citation
                .read_date
                .as_deref()
                .is_none_or(|date| date.trim().is_empty())
            {
                defects.push(BriefDefect::UnreadCitation {
                    text: citation.text.clone(),
                });
            }
        }
    }
    defects
}

/// The default lane brief, as the text a sweeper writes. `max_rounds` is at
/// the top (a standalone bound covers every loop in the brief, per R-X).
pub fn brief_template(item: &str, max_rounds: NonZeroU32) -> String {
    format!(
        "# Lane brief - {item}\n\
         max_rounds: {max_rounds}\n\
         \n\
         ## 0. Hold-out\n\
         The item's own reviewer is never the only verdict: the independent lane is the hold-out. Report both.\n\
         \n\
         ## 1. Subset first (the FIRST receipt)\n\
         Reproduce the incumbent on a measured subset before any new idea: command, count, wall time, log path.\n\
         A lane that is not a research or performance lane writes `subset: not applicable - <why>`.\n\
         \n\
         ## 2. Idea\n\
         The candidate, and the current best it would replace.\n\
         \n\
         ## 3. Critic: three-way verdict\n\
         accept (MERGE-READY) | refine (MERGE-AFTER-DISPOSITION, rounds left: N) | discard (REJECT, reason)\n\
         \n\
         ## 4. Strict comparison\n\
         The current best is <measurement from <log>>. The candidate is adopted only if a separate measurement\n\
         shows it STRICTLY better; otherwise it is discarded and the previous best stands, recorded too.\n\
         \n\
         ## 5. Ablation\n\
         For every changed component, the measured effect of removing it.\n\
         \n\
         ## 6. Evolver pad\n\
         Evolved from ALL traces (the failed attempts included), padded with the next unevaluated seeds by novelty.\n\
         \n\
         ## 7. Doc lanes\n\
         Every citation fetched and read (read date); the method commit is named and every code claim checked against it.\n\
         \n\
         ## 8. Meta-review\n\
         Does the ITEM meet the bar? On refine the IDEA changes and the downstream stages re-run.\n"
    )
}

/// One attempt in an item's trace. The failed attempts are the point: they are
/// diagnostic evidence, not noise to drop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    pub attempt: String,
    pub outcome: TraceOutcome,
    pub lesson: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceOutcome {
    Merged,
    Failed,
    Discarded,
    Closed,
}

impl TraceOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::Failed => "failed",
            Self::Discarded => "discarded",
            Self::Closed => "closed",
        }
    }
}

/// A seed idea and whether it has been evaluated yet. Unevaluated seeds are the
/// forced exploration the Evolver pads with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedIdea {
    pub id: String,
    pub novelty: u32,
    pub evaluated: bool,
}

impl SeedIdea {
    pub fn new(id: impl Into<String>, novelty: u32, evaluated: bool) -> Self {
        Self {
            id: id.into(),
            novelty,
            evaluated,
        }
    }
}

/// What the Evolver hands the next round: ideas evolved from the traces, and
/// the uncharted seeds that pad them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvolvedSet {
    pub evolved: Vec<String>,
    pub padded: Vec<String>,
}

impl EvolvedSet {
    /// Every idea, evolved first then padded.
    pub fn all(&self) -> impl Iterator<Item = &String> {
        self.evolved.iter().chain(self.padded.iter())
    }

    /// The pad was short: fewer unevaluated seeds remained than the brief asked.
    pub fn pad_is_short(&self, pad: NonZeroU32) -> bool {
        self.padded.len() < pad.get() as usize
    }
}

/// Evolve from ALL traces, then pad with the highest-novelty UNEVALUATED seeds.
///
/// Each trace contributes one evolved idea naming the attempt and its lesson,
/// so a failed PR is fuel rather than a dead end. The pad is forced: even when
/// the evolved set is rich, the next `pad` uncharted seeds come along, so the
/// search cannot collapse into the local optimum of the early seeds. Ties in
/// novelty break by id, so the pad is deterministic.
pub fn evolve(traces: &[TraceEntry], seeds: &[SeedIdea], pad: NonZeroU32) -> EvolvedSet {
    let mut evolved: Vec<String> = Vec::new();
    for trace in traces {
        let idea = if trace.lesson.trim().is_empty() {
            format!("{} ({})", trace.attempt, trace.outcome.label())
        } else {
            format!("{} ({}) - {}", trace.attempt, trace.outcome.label(), trace.lesson)
        };
        if !evolved.contains(&idea) {
            evolved.push(idea);
        }
    }
    let mut unevaluated: Vec<&SeedIdea> = seeds.iter().filter(|seed| !seed.evaluated).collect();
    unevaluated.sort_by(|a, b| b.novelty.cmp(&a.novelty).then_with(|| a.id.cmp(&b.id)));
    let padded = unevaluated
        .into_iter()
        .take(pad.get() as usize)
        .map(|seed| seed.id.clone())
        .collect();
    EvolvedSet { evolved, padded }
}

/// A measured number, with the log line it traces to (P14: no number without
/// a source).
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub label: String,
    pub value: f64,
    pub unit: String,
    pub direction: Direction,
    pub log: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    LowerIsBetter,
    HigherIsBetter,
}

impl Measurement {
    pub fn new(
        label: impl Into<String>,
        value: f64,
        unit: impl Into<String>,
        direction: Direction,
        log: impl Into<String>,
    ) -> Self {
        Self {
            label: label.into(),
            value,
            unit: unit.into(),
            direction,
            log: log.into(),
        }
    }
}

/// How a candidate stands against the current best.
#[derive(Clone, Debug, PartialEq)]
pub enum Comparison {
    StrictlyBetter,
    Equal,
    Worse,
    NotComparable { reason: String },
}

/// Strict comparison: same subject, same unit, same direction, and a real
/// difference. A tie is not an improvement.
pub fn compare_strict(best: &Measurement, candidate: &Measurement) -> Comparison {
    if best.label != candidate.label {
        return Comparison::NotComparable {
            reason: format!("different subject: {} vs {}", best.label, candidate.label),
        };
    }
    if best.unit != candidate.unit {
        return Comparison::NotComparable {
            reason: format!("different unit: {} vs {}", best.unit, candidate.unit),
        };
    }
    if best.direction != candidate.direction {
        return Comparison::NotComparable {
            reason: "different direction (lower vs higher is better)".into(),
        };
    }
    if candidate.value.is_nan() || best.value.is_nan() {
        return Comparison::NotComparable {
            reason: "a NaN measurement is not a measurement".into(),
        };
    }
    let better = match best.direction {
        Direction::LowerIsBetter => candidate.value < best.value,
        Direction::HigherIsBetter => candidate.value > best.value,
    };
    if better {
        Comparison::StrictlyBetter
    } else if candidate.value == best.value {
        Comparison::Equal
    } else {
        Comparison::Worse
    }
}

/// What adopting a candidate did: only a strict improvement replaces the best.
#[derive(Clone, Debug, PartialEq)]
pub enum Adoption {
    Adopted(Measurement),
    Discarded {
        kept: Measurement,
        comparison: Comparison,
    },
}

pub fn adopt(best: Measurement, candidate: Measurement) -> Adoption {
    match compare_strict(&best, &candidate) {
        Comparison::StrictlyBetter => Adoption::Adopted(candidate),
        comparison => Adoption::Discarded {
            kept: best,
            comparison,
        },
    }
}

/// One component's row in an ablation: the measurement with that component
/// removed.
#[derive(Clone, Debug, PartialEq)]
pub struct AblationRow {
    pub component: String,
    pub without: Measurement,
}

/// A multi-component change's breakdown: the whole and each removal.
#[derive(Clone, Debug, PartialEq)]
pub struct Ablation {
    pub full: Measurement,
    pub rows: Vec<AblationRow>,
}

/// A gap in an ablation breakdown. `NoMeasuredEffect` is a finding to record,
/// not a failure to hide: it says that component is not load-bearing.
#[derive(Clone, Debug, PartialEq)]
pub enum AblationFinding {
    MissingRow { component: String },
    MissingLog { component: String },
    NoMeasuredEffect { component: String },
    Harms { component: String },
    NotComparable { component: String, comparison: Comparison },
}

/// Every changed component must have a measured row, and every row must say
/// what removing the component did.
pub fn check_ablation(ablation: &Ablation, components: &[String]) -> Vec<AblationFinding> {
    let mut findings = Vec::new();
    for component in components {
        match ablation
            .rows
            .iter()
            .find(|row| &row.component == component)
        {
            None => findings.push(AblationFinding::MissingRow {
                component: component.clone(),
            }),
            Some(row) => {
                if row.without.log.trim().is_empty() {
                    findings.push(AblationFinding::MissingLog {
                        component: component.clone(),
                    });
                }
                match compare_strict(&ablation.full, &row.without) {
                    Comparison::Equal => findings.push(AblationFinding::NoMeasuredEffect {
                        component: component.clone(),
                    }),
                    comparison @ Comparison::NotComparable { .. } => {
                        findings.push(AblationFinding::NotComparable {
                            component: component.clone(),
                            comparison,
                        });
                    }
                    // Removing the component made the result BETTER: the
                    // component is not pulling its weight.
                    Comparison::StrictlyBetter => findings.push(AblationFinding::Harms {
                        component: component.clone(),
                    }),
                    // Removing it made the result worse: the component helps.
                    Comparison::Worse => {}
                }
            }
        }
    }
    findings
}

/// A named stage of the item's pipeline, for the meta-review's re-run list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageName {
    Subset,
    FullSet,
    Evolve,
    Ablation,
    Drafting,
    Review,
}

impl StageName {
    pub fn label(self) -> &'static str {
        match self {
            Self::Subset => "subset",
            Self::FullSet => "full-set",
            Self::Evolve => "evolve",
            Self::Ablation => "ablation",
            Self::Drafting => "drafting",
            Self::Review => "review",
        }
    }
}

/// One line of the item's done-means, and whether the work meets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoneMean {
    pub text: String,
    pub met: bool,
}

impl DoneMean {
    pub fn new(text: impl Into<String>, met: bool) -> Self {
        Self {
            text: text.into(),
            met,
        }
    }
}

/// What the item-level review reads: the bar, not the PR's diff.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ItemEvidence {
    pub done_means: Vec<DoneMean>,
}

/// The item-level answer. `SendBack` changes the IDEA, not the prose, and
/// names the downstream stages that re-run from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaVerdict {
    Accept,
    SendBack {
        idea_change: String,
        rerun: Vec<StageName>,
    },
}

/// The item-level meta-review: does the ITEM meet the owner's bar? A PR can be
/// merge-ready and the item still not done; then the work goes back to the
/// idea and the downstream stages re-run. No recorded bar is itself a send-back
/// ("record the done-means first"), never an accept.
pub fn meta_review(evidence: &ItemEvidence) -> MetaVerdict {
    if evidence.done_means.is_empty() {
        return MetaVerdict::SendBack {
            idea_change: "no done-means recorded: the item bar is unknown, so record it before judging".into(),
            rerun: vec![StageName::Review],
        };
    }
    let unmet: Vec<&str> = evidence
        .done_means
        .iter()
        .filter(|mean| !mean.met)
        .map(|mean| mean.text.as_str())
        .collect();
    if unmet.is_empty() {
        MetaVerdict::Accept
    } else {
        MetaVerdict::SendBack {
            idea_change: format!("the item bar is not met: {}", unmet.join("; ")),
            rerun: vec![
                StageName::Subset,
                StageName::Ablation,
                StageName::Drafting,
                StageName::Review,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rounds(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).unwrap()
    }

    fn measurement(value: f64) -> Measurement {
        Measurement::new("latency", value, "ms", Direction::LowerIsBetter, "box.log:12")
    }

    // P1: the loop stops AT the budget, and the receipt names every round.
    #[test]
    fn the_stage_loop_stops_at_the_budget() {
        let stage = Stage::new("v0".to_string(), rounds(3));
        let mut refinements = 0;
        let receipt = stage.run(
            |_candidate, _round| RoundVerdict::refine("needs work"),
            |candidate, _feedback| {
                refinements += 1;
                format!("{candidate}+")
            },
        );
        assert_eq!(receipt.rounds.len(), 3);
        assert_eq!(receipt.verdicts(), vec!["refine", "refine", "refine"]);
        assert!(receipt.exhausted);
        assert!(receipt.candidate.is_none());
        assert!(!receipt.accepted());
        // The last round's refine has nowhere to go: it is never called.
        assert_eq!(refinements, 2);
    }

    #[test]
    fn a_receipt_names_each_rounds_verdict() {
        let stage = Stage::new(0, rounds(4));
        let receipt = stage.run(
            |candidate, _round| {
                if *candidate < 2 {
                    RoundVerdict::refine("more")
                } else {
                    RoundVerdict::accept()
                }
            },
            |candidate, _feedback| candidate + 1,
        );
        assert_eq!(receipt.verdicts(), vec!["refine", "refine", "accept"]);
        assert_eq!(receipt.rounds[2].round, 3);
        assert!(receipt.accepted());
        assert_eq!(receipt.candidate, Some(2));
    }

    #[test]
    fn a_discard_ends_the_loop_with_nothing_kept() {
        let stage = Stage::new("v0", rounds(5));
        let receipt = stage.run(
            |_candidate, _round| RoundVerdict::discard("substantially worse"),
            |candidate, _feedback| candidate,
        );
        assert_eq!(receipt.rounds.len(), 1);
        assert_eq!(receipt.verdicts(), vec!["discard"]);
        assert!(!receipt.exhausted);
        assert!(receipt.candidate.is_none());
    }

    // P2: the verdict budget counts down and closes at zero.
    #[test]
    fn the_verdict_budget_counts_down_and_closes() {
        let mut budget = VerdictBudget::new(rounds(2));
        assert_eq!(
            budget.adjudicate(&RoundVerdict::refine("round 1")),
            BudgetOutcome::Refined { rounds_left: 1 }
        );
        assert_eq!(budget.rounds_used(), 1);
        assert_eq!(
            budget.adjudicate(&RoundVerdict::refine("round 2")),
            BudgetOutcome::Closed {
                reason: "rounds exhausted after: round 2".into(),
                exhausted: true,
            }
        );
        assert_eq!(budget.rounds_left(), 0);
        // At zero, even another refine stays closed.
        assert!(matches!(
            budget.adjudicate(&RoundVerdict::refine("again")),
            BudgetOutcome::Closed { exhausted: true, .. }
        ));
    }

    #[test]
    fn an_accept_or_discard_ends_the_budget() {
        let mut budget = VerdictBudget::new(rounds(3));
        assert_eq!(
            budget.adjudicate(&RoundVerdict::accept()),
            BudgetOutcome::Accepted
        );
        let mut budget = VerdictBudget::new(rounds(3));
        assert_eq!(
            budget.adjudicate(&RoundVerdict::discard("no")),
            BudgetOutcome::Closed {
                reason: "no".into(),
                exhausted: false,
            }
        );
    }

    // P3: subset-first is the default brief shape.
    #[test]
    fn a_brief_without_a_subset_receipt_is_a_defect() {
        let brief = LaneBrief {
            item: "308".into(),
            max_rounds: rounds(2),
            subset_receipt: None,
            current_best: Some("12 ms from box.log:12".into()),
            components: vec![],
            ablation_rows: vec![],
            doc_lane: false,
            citations: vec![],
            method_commit: None,
        };
        assert_eq!(check_brief(&brief), vec![BriefDefect::MissingSubsetReceipt]);
    }

    #[test]
    fn an_explicit_not_applicable_subset_is_accepted() {
        let brief = LaneBrief {
            item: "308".into(),
            max_rounds: rounds(2),
            subset_receipt: Some("subset: not applicable - policy text, no benchmark".into()),
            current_best: Some("the policy table at main".into()),
            components: vec!["lane".into()],
            ablation_rows: vec!["lane".into()],
            doc_lane: true,
            citations: vec![Citation::new("the paper", Some("arXiv:2609.19644"), Some("2026-12-09"))],
            method_commit: Some("25acb96f".into()),
        };
        assert!(check_brief(&brief).is_empty(), "{:?}", check_brief(&brief));
    }

    #[test]
    fn a_multi_component_brief_needs_a_row_per_component() {
        let brief = LaneBrief {
            item: "308".into(),
            max_rounds: rounds(2),
            subset_receipt: Some("not applicable - no benchmark".into()),
            current_best: Some("x".into()),
            components: vec!["termdir".into(), "pack".into(), "doc-index".into()],
            ablation_rows: vec!["termdir".into()],
            doc_lane: false,
            citations: vec![],
            method_commit: None,
        };
        let defects = check_brief(&brief);
        assert!(defects.contains(&BriefDefect::MissingAblationRow {
            component: "pack".into()
        }));
        assert!(defects.contains(&BriefDefect::MissingAblationRow {
            component: "doc-index".into()
        }));
        assert!(!defects.contains(&BriefDefect::MissingAblationRow {
            component: "termdir".into()
        }));
    }

    #[test]
    fn a_doc_lane_needs_a_commit_and_verified_references() {
        let brief = LaneBrief {
            item: "308".into(),
            max_rounds: rounds(2),
            subset_receipt: Some("not applicable - doc lane".into()),
            current_best: Some("the doc at main".into()),
            components: vec![],
            ablation_rows: vec![],
            doc_lane: true,
            citations: vec![
                Citation::new("sourced and read", Some("arXiv:2609.19644"), Some("2026-12-09")),
                Citation::new("sourced only", Some("arXiv:2601.22638"), None::<String>),
                Citation::new("neither", None::<String>, None::<String>),
            ],
            method_commit: None,
        };
        let defects = check_brief(&brief);
        assert!(defects.contains(&BriefDefect::MissingMethodCommit));
        assert!(defects.contains(&BriefDefect::UnreadCitation {
            text: "sourced only".into()
        }));
        assert!(defects.contains(&BriefDefect::UnsourcedCitation {
            text: "neither".into()
        }));
        assert!(!defects.contains(&BriefDefect::UnreadCitation {
            text: "sourced and read".into()
        }));
    }

    #[test]
    fn the_template_carries_the_default_shape() {
        let template = brief_template("308", rounds(3));
        for required in [
            "max_rounds: 3",
            "Subset first",
            "accept",
            "refine",
            "discard",
            "STRICTLY better",
            "Ablation",
            "Evolver pad",
            "Hold-out",
            "Meta-review",
        ] {
            assert!(template.contains(required), "missing {required} in {template}");
        }
    }

    // P4: the Evolver reads all traces and pads with unevaluated seeds.
    #[test]
    fn the_evolver_reads_failed_traces_and_pads_with_uncharted_seeds() {
        let traces = vec![
            TraceEntry {
                attempt: "PR #4 round 1".into(),
                outcome: TraceOutcome::Failed,
                lesson: "mask the mirror and target paths".into(),
            },
            TraceEntry {
                attempt: "PR #91".into(),
                outcome: TraceOutcome::Closed,
                lesson: "gate blocked by workspace pins".into(),
            },
        ];
        let seeds = vec![
            SeedIdea::new("subset-first", 9, false),
            SeedIdea::new("strict-comparison", 7, false),
            SeedIdea::new("already-tried", 99, true),
            SeedIdea::new("meta-review", 8, false),
        ];
        let evolved = evolve(&traces, &seeds, rounds(2));
        assert_eq!(evolved.evolved.len(), 2);
        assert!(evolved.evolved[0].contains("failed"));
        assert!(evolved.evolved[0].contains("mask the mirror"));
        // The evaluated seed is never padded, whatever its novelty.
        assert_eq!(evolved.padded, vec!["subset-first", "meta-review"]);
        assert!(!evolved.padded.contains(&"already-tried".to_string()));
        assert!(!evolved.pad_is_short(rounds(2)));
    }

    #[test]
    fn the_pad_is_forced_even_when_the_evolved_set_is_rich() {
        let traces = vec![TraceEntry {
            attempt: "PR #8".into(),
            outcome: TraceOutcome::Merged,
            lesson: "the SRE delegation line".into(),
        }];
        let seeds = vec![SeedIdea::new("p3", 1, false), SeedIdea::new("p4", 2, false)];
        let evolved = evolve(&traces, &seeds, rounds(2));
        assert_eq!(evolved.padded.len(), 2);
        assert_eq!(evolved.all().count(), 3);
    }

    #[test]
    fn the_pad_reports_when_fewer_seeds_remain() {
        let seeds = vec![SeedIdea::new("only", 1, false)];
        let evolved = evolve(&[], &seeds, rounds(3));
        assert!(evolved.pad_is_short(rounds(3)));
        assert_eq!(evolved.padded, vec!["only"]);
    }

    // P5: strict comparison before any improvement replaces the best.
    #[test]
    fn only_a_strict_improvement_is_adopted() {
        let best = measurement(10.0);
        assert!(matches!(
            adopt(best.clone(), measurement(9.0)),
            Adoption::Adopted(_)
        ));
        assert!(matches!(
            adopt(best.clone(), measurement(10.0)),
            Adoption::Discarded {
                comparison: Comparison::Equal,
                ..
            }
        ));
        assert!(matches!(
            adopt(best.clone(), measurement(11.0)),
            Adoption::Discarded {
                comparison: Comparison::Worse,
                ..
            }
        ));
    }

    #[test]
    fn incomparable_measurements_are_not_improvements() {
        let best = measurement(10.0);
        let other_unit = Measurement::new("latency", 1.0, "s", Direction::LowerIsBetter, "log");
        assert!(matches!(
            adopt(best.clone(), other_unit),
            Adoption::Discarded {
                comparison: Comparison::NotComparable { .. },
                ..
            }
        ));
        let other_direction =
            Measurement::new("latency", 1.0, "ms", Direction::HigherIsBetter, "log");
        assert!(matches!(
            adopt(best.clone(), other_direction),
            Adoption::Discarded {
                comparison: Comparison::NotComparable { .. },
                ..
            }
        ));
        let nan = measurement(f64::NAN);
        assert!(matches!(
            adopt(best, nan),
            Adoption::Discarded {
                comparison: Comparison::NotComparable { .. },
                ..
            }
        ));
    }

    // P6: ablation as a gate.
    #[test]
    fn an_ablation_names_every_missing_or_empty_row() {
        let ablation = Ablation {
            full: measurement(10.0),
            rows: vec![
                AblationRow {
                    component: "termdir".into(),
                    without: measurement(20.0),
                },
                AblationRow {
                    component: "pack".into(),
                    without: measurement(10.0),
                },
                AblationRow {
                    component: "doc-index".into(),
                    without: Measurement::new("latency", 5.0, "ms", Direction::LowerIsBetter, ""),
                },
            ],
        };
        let findings = check_ablation(&ablation, &["termdir".into(), "pack".into(), "doc-index".into(), "absent".into()]);
        assert!(findings.contains(&AblationFinding::MissingRow {
            component: "absent".into()
        }));
        assert!(findings.contains(&AblationFinding::NoMeasuredEffect {
            component: "pack".into()
        }));
        assert!(findings.contains(&AblationFinding::Harms {
            component: "doc-index".into()
        }));
        assert!(!findings.contains(&AblationFinding::MissingRow {
            component: "termdir".into()
        }));
    }

    #[test]
    fn an_ablation_row_without_a_log_is_a_finding() {
        let ablation = Ablation {
            full: measurement(10.0),
            rows: vec![AblationRow {
                component: "c".into(),
                without: Measurement::new("latency", 12.0, "ms", Direction::LowerIsBetter, ""),
            }],
        };
        assert_eq!(
            check_ablation(&ablation, &["c".into()]),
            vec![AblationFinding::MissingLog {
                component: "c".into()
            }]
        );
    }

    // P9: reference verification and method-code alignment.
    #[test]
    fn a_doc_lane_with_an_unsourced_citation_is_not_clean() {
        let doc = DocLane {
            citations: vec![
                Citation::new("paper", Some("arXiv:2609.19644"), Some("2026-12-09")),
                Citation::new("blog", None::<String>, Some("2026-12-09")),
                Citation::new("unread", Some("arXiv:2601.22638"), None::<String>),
            ],
            method_commit: Some("25acb96f".into()),
            code_claims: vec![CodeClaim::new("telos-policy/src/lane.rs", "Stage")],
        };
        let tree = |path: &str, symbol: &str| path == "telos-policy/src/lane.rs" && symbol == "Stage";
        let findings = audit_doc_lane(&doc, &tree);
        assert_eq!(
            findings,
            vec![
                DocFinding::UnsourcedCitation {
                    text: "blog".into()
                },
                DocFinding::UnreadCitation {
                    text: "unread".into()
                },
            ]
        );
    }

    #[test]
    fn a_doc_lane_without_a_method_commit_cannot_align() {
        let doc = DocLane {
            citations: vec![],
            method_commit: None,
            code_claims: vec![CodeClaim::new("a.rs", "f")],
        };
        let findings = audit_doc_lane(&doc, &|_path, _symbol| true);
        assert_eq!(findings, vec![DocFinding::MissingMethodCommit]);
    }

    #[test]
    fn a_code_claim_that_is_not_in_the_tree_is_misaligned() {
        let doc = DocLane {
            citations: vec![],
            method_commit: Some("abc".into()),
            code_claims: vec![
                CodeClaim::new("there.rs", "Yes"),
                CodeClaim::new("gone.rs", "No"),
            ],
        };
        let tree = |path: &str, _symbol: &str| path == "there.rs";
        assert_eq!(
            audit_doc_lane(&doc, &tree),
            vec![DocFinding::UnalignedCodeClaim {
                path: "gone.rs".into(),
                symbol: "No".into(),
            }]
        );
    }

    // P8: the meta-review can send the work back to the idea.
    #[test]
    fn a_merge_ready_pr_does_not_make_a_done_item() {
        let evidence = ItemEvidence {
            done_means: vec![
                DoneMean::new("PR #91 merged", true),
                DoneMean::new("subset-first in the default brief", false),
            ],
        };
        let MetaVerdict::SendBack { idea_change, rerun } = meta_review(&evidence) else {
            panic!("a met PR bar with an unmet item bar must send the work back");
        };
        assert!(idea_change.contains("subset-first"));
        assert!(rerun.contains(&StageName::Ablation));
        assert!(rerun.contains(&StageName::Review));
    }

    #[test]
    fn a_met_bar_is_accepted() {
        let evidence = ItemEvidence {
            done_means: vec![DoneMean::new("all of it", true)],
        };
        assert_eq!(meta_review(&evidence), MetaVerdict::Accept);
    }

    #[test]
    fn no_recorded_bar_is_a_send_back_not_an_accept() {
        let evidence = ItemEvidence::default();
        assert!(matches!(
            meta_review(&evidence),
            MetaVerdict::SendBack { .. }
        ));
    }
}
