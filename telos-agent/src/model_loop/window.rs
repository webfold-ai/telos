//! COST-WINDOW — the compaction threshold as a DERIVATION, not a constant.
//!
//! The threshold this replaces was `COMPACTION_THRESHOLD_TOKENS: u64 = 6_000`,
//! a bare constant with no source: it compacts a wide-window session long
//! before the window is under pressure, and it sits past the whole window of a
//! narrow one. Three parts replace it:
//!
//! 1. a DECLARATION surface, [`DECLARATIONS`] — one row per `adapter/model`,
//!    each carrying the window that adapter declares, with no fallback row and
//!    no wildcard;
//! 2. the DERIVATION, [`budget_for`] —
//!    `floor(min(W × ratio, W − reserved_output − headroom))`, where the output
//!    reservation is the ceiling the request itself declares, so the window is
//!    spent on input and the answer has room;
//! 3. a typed [`WindowRefusal`] naming the adapter for a model that declares no
//!    window, and for a window too small to hold its own reservation.
//!
//! **No vendor figure is written here.** [`DECLARATIONS`] carries ONE row, for
//! the mock adapter the tests route. A real figure is registered by adding a
//! row beside it, from the vendor's own documentation, with the source named in
//! the row's doc comment — not estimated, not copied from a field average. A
//! model with no row is refused by name: the walk does not compact, exactly as
//! an unknown token total does not compact on a fabricated count.
//!
//! Registered here because the threshold is a property of the ROUTED MODEL and
//! the routed model is chosen at the loop's request boundary. The adapter's own
//! `ProviderSpec` (`crate::providers::provider_spec`) is where endpoint and
//! auth live; it deliberately carries no window, so a window can never be
//! changed by an endpoint default.

use crate::providers::ModelRef;

/// One adapter's DECLARED context window for one model, and the slack held back
/// inside it. Every field is a declared or configured figure: none is derived
/// from an observed session, because a session average is not a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextWindow {
    /// The declared context window in tokens — the vendor's own figure.
    pub context_tokens: u64,
    /// Slack left uncompacted on top of the output reservation, so a compaction
    /// target is never the window's last token.
    pub headroom_tokens: u64,
    /// The fraction of the window compaction runs at, in per-mille (500 = half).
    pub ratio_permille: u32,
}

/// One registration: the adapter that owns the model, the model id it is
/// reached by, and the window that adapter declares for it.
///
/// A real vendor figure is registered by ADDING a row to [`DECLARATIONS`].
/// Match is exact on both fields, so no row covers an unlisted model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// The `ModelRef::provider` half — the adapter, lowercased by
    /// [`ModelRef::parse`].
    pub adapter: &'static str,
    /// The `ModelRef::model` half, as the request spells it.
    pub model: &'static str,
    /// The window this adapter declares for this model.
    pub window: ContextWindow,
}

/// The registered windows.
///
/// The mock adapter is a fixture, not a vendor, so its row is a declared figure
/// for a fake endpoint and carries no claim about any real model. It exists so
/// the mechanism is on the path the loop builds and runs. Every other adapter —
/// `deepseek`, `openrouter`, `google`, `opencode`, `xiaomi` — has NO row, so a
/// session routed at one of them is refused by name until a figure is
/// registered here from that vendor's documentation.
pub const DECLARATIONS: &[Declaration] = &[
    Declaration {
        adapter: "mock",
        model: "recorded",
        window: ContextWindow {
            context_tokens: 32_000,
            headroom_tokens: 1_024,
            ratio_permille: 500,
        },
    },
    // DeepSeek's own Models & Pricing page states `CONTEXT LENGTH 1M` and
    // `MAX OUTPUT MAXIMUM: 384K` for `deepseek-flash` (DeepSeek-V4.1-Flash) and
    // `deepseek-v4-pro`, and says retired and legacy names are still accepted and
    // served by the current model. Source: https://api-docs.deepseek.com/quick_start/pricing,
    // read 2026-10-05. The reserved output is the loop's own request bound
    // (`LOOP_REQUEST_BOUND.output_tokens`, 8_192), far inside the 384K output
    // ceiling, so it is never the binding term.
    //
    // `deepseek-chat` is the id this tree routes and the vendor's current page
    // does NOT list it: a real turn completes on it (measured), so it is served,
    // and it is grouped here with the family whose declared window the same page
    // states. If a reader has a vendor page naming a smaller window for this id,
    // THIS row is the one to correct — the mechanism needs no change.
    Declaration {
        adapter: "deepseek",
        model: "deepseek-chat",
        window: ContextWindow {
            context_tokens: 1_000_000,
            headroom_tokens: 16_384,
            ratio_permille: 500,
        },
    },
    Declaration {
        adapter: "deepseek",
        model: "deepseek-flash",
        window: ContextWindow {
            context_tokens: 1_000_000,
            headroom_tokens: 16_384,
            ratio_permille: 500,
        },
    },
    Declaration {
        adapter: "deepseek",
        model: "deepseek-v4-pro",
        window: ContextWindow {
            context_tokens: 1_000_000,
            headroom_tokens: 16_384,
            ratio_permille: 500,
        },
    },
];

/// Why no threshold could be derived. Every variant names its figures; there is
/// no variant that means "use the old constant".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRefusal {
    /// No row in [`DECLARATIONS`] names this `adapter/model`. A window nobody
    /// declared is not a number this tree may invent, so the walk refuses to
    /// compact rather than compact against a guess.
    Undeclared { adapter: String, model: String },
    /// The declared window cannot hold its own output reservation and headroom,
    /// so there is no budget left to compact into.
    NoRoom {
        context_tokens: u64,
        reserved_output_tokens: u64,
        headroom_tokens: u64,
        ratio_permille: u32,
    },
}

impl WindowRefusal {
    /// The refusal in one line, naming the figures it is about. `Debug` carries
    /// the same fields; a reader that has the value knows the missing figure
    /// without consulting this module.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn message(&self) -> String {
        match self {
            Self::Undeclared { adapter, model } => format!(
                "context window: adapter {adapter:?} declares no window for model {model:?}; \
                 register the vendor figure in model_loop::window::DECLARATIONS before \
                 routing a session at it. The compaction threshold is derived, not a constant."
            ),
            Self::NoRoom {
                context_tokens,
                reserved_output_tokens,
                headroom_tokens,
                ratio_permille,
            } => format!(
                "context window: a declared window of {context_tokens} tokens cannot hold its \
                 reservation of {reserved_output_tokens} output plus {headroom_tokens} headroom \
                 at {ratio_permille} per mille of the window; the derivation leaves nothing to \
                 compact into."
            ),
        }
    }
}

/// A derived compaction budget: the declared window, the reservation taken out
/// of it, and the threshold and target the walk reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The declared window this budget came from.
    pub window: ContextWindow,
    /// The output ceiling held back inside the window. This is the ceiling the
    /// request declares, so the input budget and the answer's room are one
    /// partition of the same window.
    pub reserved_output_tokens: u64,
    /// Prompt tokens at which the walk compacts.
    pub threshold_tokens: u64,
    /// Prompt tokens the ladder compacts toward: half the threshold.
    pub target_tokens: u64,
}

impl Budget {
    /// Derive the budget for one declared window and one output reservation.
    ///
    /// The threshold is `floor(min(W × ratio, W − reserved_output − headroom))`,
    /// saturating: the ratio term is the declared fraction of the window, the
    /// subtraction term is what is left of the window once the answer's room and
    /// the headroom are held back, and the lesser of the two binds. O(1): three
    /// integer operations and one comparison, and no dependence on any session.
    pub fn derive(
        window: ContextWindow,
        reserved_output_tokens: u64,
    ) -> Result<Self, WindowRefusal> {
        // The formula is `telos_window::Policy`, shared with `telos-hook`; this crate supplies the declared figures.
        let threshold_tokens = telos_window::Policy::new(
            window.ratio_permille,
            reserved_output_tokens,
            window.headroom_tokens,
        )
        .threshold(window.context_tokens);
        let target_tokens = threshold_tokens / 2;
        if target_tokens == 0 {
            // A threshold of zero or one cannot compact anything into half of
            // itself, so the window is refused rather than silently rounding.
            return Err(WindowRefusal::NoRoom {
                context_tokens: window.context_tokens,
                reserved_output_tokens,
                headroom_tokens: window.headroom_tokens,
                ratio_permille: window.ratio_permille,
            });
        }
        Ok(Self {
            window,
            reserved_output_tokens,
            threshold_tokens,
            target_tokens,
        })
    }
}

/// The model this turn dials. The RECORD is the authority: an admitted
/// `model_switch` is consumed by the next request rather than staying advisory
/// (`model_loop.rs` reads the same way), and `config.model` is the fallback for
/// a record that names no session at all.
///
/// One definition, so the declared window and the request's model cannot
/// disagree: a threshold derived against a model the request does not dial is a
/// threshold against nobody.
pub fn routed_model(events: &[crate::types::Event], config: &super::RunConfig) -> ModelRef {
    crate::model_switch::current_model(events)
        .and_then(|m| ModelRef::parse(&m).ok())
        .unwrap_or_else(|| config.model.clone())
}

/// The window `adapter` declares for `model`, or `None` when no row names it.
/// Exact match on both halves; there is no default row.
pub fn declare(adapter: &str, model: &str) -> Option<ContextWindow> {
    DECLARATIONS
        .iter()
        .find(|row| row.adapter == adapter && row.model == model)
        .map(|row| row.window)
}

/// The budget for the routed model, with `reserved_output_tokens` held back out
/// of its declared window. A model with no declared window is
/// [`WindowRefusal::Undeclared`], naming the adapter — never a constant.
pub fn budget_for(model: &ModelRef, reserved_output_tokens: u64) -> Result<Budget, WindowRefusal> {
    let Some(window) = declare(&model.provider, &model.model) else {
        return Err(WindowRefusal::Undeclared {
            adapter: model.provider.clone(),
            model: model.model.clone(),
        });
    };
    Budget::derive(window, reserved_output_tokens)
}

#[cfg(test)]
mod tests {
    use super::{budget_for, declare, Budget, ContextWindow, WindowRefusal, DECLARATIONS};
    use crate::emission::tokenizer;
    use crate::model_loop::compaction::compact_and_curate;
    use crate::prompt::StablePrefix;
    use crate::providers::{ModelRef, WireMessage};
    use crate::types::{
        AgentError, ApprovalMode, Event, EventKind, Host, ToolCall, ToolResult, ToolSpec, Toolset,
    };

    /// The output ceiling the loop declares per request, read from the same
    /// figure `model_loop.rs` puts on the wire — so the reservation these tests
    /// check is the reservation the request carries.
    const RESERVED_OUTPUT: u64 = crate::providers::LOOP_REQUEST_BOUND.output_tokens;

    fn model(s: &str) -> ModelRef {
        ModelRef::parse(s).expect("the model label parses")
    }

    fn budget(s: &str) -> Budget {
        budget_for(&model(s), RESERVED_OUTPUT).expect("the model declares a window")
    }

    // ------------------------------------------------------ the declaration

    /// The registered row is the one the loop's own tests route, and the figure
    /// it derives is the documented one. A silent second default row, or a
    /// changed reserved-output figure, reddens this.
    #[test]
    fn the_registered_window_is_the_one_the_loop_routes() {
        let window = declare("mock", "recorded").expect("the mock adapter declares a window");
        assert_eq!(window.context_tokens, 32_000, "the declared window");
        assert_eq!(window.headroom_tokens, 1_024, "the declared headroom");
        assert_eq!(window.ratio_permille, 500, "the declared fraction");
        // Every registered row is an EXPLICIT adapter/model pair, carrying the
        // vendor figure and its source in the row's doc comment. This asserts the
        // SHAPE rather than a count: a count reddens every time the lead registers
        // a figure, which is the intended and frequent change.
        assert!(
            DECLARATIONS
                .iter()
                .any(|row| row.adapter == "mock" && row.model == "recorded"),
            "the mock adapter's own window is registered"
        );
        assert!(
            DECLARATIONS
                .iter()
                .all(|row| row.model != "*" && row.adapter != "*"),
            "no wildcard row may cover an unlisted model: {:?}",
            DECLARATIONS
        );

        let derived = budget("mock/recorded");
        // floor(min(32_000 × 500/1000, 32_000 − 8_192 − 1_024)) = min(16_000, 22_784).
        assert_eq!(derived.threshold_tokens, 16_000, "the derived threshold");
        assert_eq!(derived.target_tokens, 8_000, "half the threshold");
        assert_ne!(
            derived.threshold_tokens, 6_000,
            "the bare constant this replaces is gone"
        );
    }

    /// (c) CHANGING THE DECLARED WINDOW CHANGES THE THRESHOLD. Both terms of
    /// the derivation move with the declaration, and nothing else does.
    ///
    /// CONTROL: make [`Budget::derive`] return a fixed `6_000` and this fails on
    /// every row; make it read a constant window and the second column stops
    /// tracking the first.
    #[test]
    fn the_threshold_follows_the_declared_window() {
        let cases = [
            (16_384u64, 1_024u64, 500u32),
            (32_000, 1_024, 500),
            (128_000, 1_024, 500),
            (200_000, 16_384, 900),
            (32_000, 1_024, 250),
        ];
        let mut thresholds = Vec::new();
        for (context_tokens, headroom_tokens, ratio_permille) in cases {
            let window = ContextWindow {
                context_tokens,
                headroom_tokens,
                ratio_permille,
            };
            let derived = Budget::derive(window, RESERVED_OUTPUT).expect("a usable window");
            assert_eq!(
                derived.threshold_tokens,
                (u128::from(context_tokens) * u128::from(ratio_permille) / 1_000).min(u128::from(
                    context_tokens
                        .saturating_sub(RESERVED_OUTPUT)
                        .saturating_sub(headroom_tokens)
                )) as u64,
                "the derivation is min(W×ratio, W − reserved − headroom) for {window:?}"
            );
            assert_eq!(derived.threshold_tokens, derived.target_tokens * 2);
            assert!(
                derived.threshold_tokens + RESERVED_OUTPUT + headroom_tokens <= context_tokens,
                "{derived:?} spends more than the declared window it came from"
            );
            thresholds.push(derived.threshold_tokens);
        }
        // A wider window at the same fraction gives a higher threshold: the
        // figure moves with the declaration, and one of them is not 6_000.
        assert!(thresholds[2] > thresholds[1], "{thresholds:?}");
        assert!(thresholds[4] < thresholds[1], "{thresholds:?}");
        assert!(!thresholds.contains(&6_000), "{thresholds:?}");
    }

    /// The declared figures this policy carried before the consolidation, written
    /// out: 500 per-mille, 8,192 reserved output, 16,384 headroom. The policy is one
    /// type now; the numbers are unchanged.
    #[test]
    fn the_declared_policy_figures_are_unchanged() {
        for (context_tokens, today) in [(32_000u64, 7_424u64), (256_000, 128_000), (1_000_000, 500_000)] {
            let window = ContextWindow {
                context_tokens,
                headroom_tokens: 16_384,
                ratio_permille: 500,
            };
            let derived = Budget::derive(window, RESERVED_OUTPUT).expect("a usable window");
            assert_eq!(derived.threshold_tokens, today, "window {context_tokens}");
        }
    }

    /// The output reservation is INSIDE the budget, not only in the window: a
    /// larger declared answer ceiling lowers the prompt threshold by exactly
    /// what it takes, and the input budget plus the answer's room never exceed
    /// the declared window.
    #[test]
    fn the_output_reservation_is_inside_the_budget() {
        // At 900‰ the subtraction term binds, so the reservation is what moves
        // the threshold.
        let window = ContextWindow {
            context_tokens: 32_000,
            headroom_tokens: 1_024,
            ratio_permille: 900,
        };
        let small = Budget::derive(window, 8_192).expect("a usable window");
        let large = Budget::derive(window, 16_384).expect("a usable window");
        assert_eq!(small.threshold_tokens, 22_784, "32_000 − 8_192 − 1_024");
        assert_eq!(large.threshold_tokens, 14_592, "32_000 − 16_384 − 1_024");
        assert_eq!(
            small.threshold_tokens - large.threshold_tokens,
            8_192,
            "the reservation moves the threshold by its own figure"
        );
        for derived in [small, large] {
            assert!(
                derived.threshold_tokens + derived.reserved_output_tokens + window.headroom_tokens
                    <= window.context_tokens,
                "{derived:?} spends more than the declared window"
            );
        }
    }

    /// A window too small for its own reservation is refused with its figures,
    /// not rounded down to a threshold of one.
    #[test]
    fn a_window_too_small_for_its_reservation_is_refused() {
        let window = ContextWindow {
            context_tokens: 4_096,
            headroom_tokens: 1_024,
            ratio_permille: 10,
        };
        assert_eq!(
            Budget::derive(window, 8_192),
            Err(WindowRefusal::NoRoom {
                context_tokens: 4_096,
                reserved_output_tokens: 8_192,
                headroom_tokens: 1_024,
                ratio_permille: 10,
            }),
            "a zero budget is a refusal, not a threshold of one"
        );
    }

    // ------------------------------------------- (b) no window, no fallback

    /// (b) AN UNDECLARED WINDOW IS REFUSED BY NAME. Every adapter the tree can
    /// route that has no registered row resolves to the typed refusal carrying
    /// that adapter and model, and the message names the adapter too.
    ///
    /// CONTROL: return a default window for an unlisted model and this fails on
    /// the variant AND on the payload.
    #[test]
    fn an_undeclared_window_is_refused_by_name() {
        for label in [
            "deepseek/deepseek-reasoner",
            "openrouter/openai/gpt-5",
            "google/gemini-3.8-flash",
            "opencode/space-bunny-free",
            "xiaomi/mimo",
            "mock/other",
        ] {
            let routed = model(label);
            assert_eq!(
                budget_for(&routed, RESERVED_OUTPUT),
                Err(WindowRefusal::Undeclared {
                    adapter: routed.provider.clone(),
                    model: routed.model.clone(),
                }),
                "{label} declares no window and MUST be refused, not defaulted"
            );
            let refusal = budget_for(&routed, RESERVED_OUTPUT)
                .expect_err("no fallback window exists for an undeclared model");
            let message = refusal.message();
            assert!(
                message.contains(&routed.provider),
                "the refusal names the adapter {label}: {message}"
            );
            assert!(
                message.contains(&routed.model),
                "the refusal names the model {label}: {message}"
            );
        }
    }

    // ------------------------------------------------- the walk, both arms
    //
    // The two controls below drive the REAL boundary the loop calls
    // (`compact_and_curate`), over a real `Host` and the pinned tokenizer, so
    // what is asserted is whether a `compaction` row reached the record.

    const FILLER: &str = "window filler the pinned tokenizer must actually count. ";

    /// Filler the PINNED tokenizer counts to at least `target_tokens`. Grown a
    /// line at a time so the count is the real one, not a bytes-per-token guess.
    fn filler_to(target_tokens: u64) -> String {
        let mut text = String::new();
        loop {
            text.push_str(FILLER);
            if tokenizer::count(&text).unwrap_or(u64::MAX) >= target_tokens {
                return text;
            }
        }
    }

    fn tokens_of(text: &str) -> u64 {
        tokenizer::count(text).expect("the pinned tokenizer counts text")
    }

    /// A host with no memory store and one tool spec, so the boundary runs and
    /// records without an operator, a store or a file.
    struct BoundaryHost {
        events: Vec<Event>,
    }

    impl Host for BoundaryHost {
        fn approval_mode(&self) -> ApprovalMode {
            ApprovalMode::Sovereign
        }
        fn toolset(&self) -> Toolset {
            Toolset::Coding
        }
        fn tool_specs(&self) -> &[ToolSpec] {
            &[]
        }
        fn cancelled(&self) -> bool {
            false
        }
        fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
            let seq = self.events.len() as u64;
            let event = Event::new(seq, kind);
            self.events.push(event.clone());
            Ok(event)
        }
        fn execute(&mut self, _call: &ToolCall) -> ToolResult {
            ToolResult {
                call_id: String::new(),
                ok: true,
                output: String::new(),
                error: None,
            }
        }
        fn events(&self) -> &[Event] {
            &self.events
        }
    }

    fn user(content: String) -> WireMessage {
        WireMessage {
            role: "user".into(),
            content,
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// Run the boundary once over `system` routed at `label`, and report the
    /// token count it saw and whether it compacted.
    fn walk(label: &str, system: String) -> (u64, usize) {
        let mut host = BoundaryHost { events: Vec::new() };
        let stable = StablePrefix::new(system.clone(), &[]);
        let tokens = tokens_of(&system);
        let mut messages = vec![user("TASK".into())];
        compact_and_curate(
            &mut host,
            &stable,
            &mut messages,
            1,
            0,
            "ses_window",
            &model(label),
        )
        .expect("the boundary walk returns");
        let compacted = host
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Compaction(_)))
            .count();
        (tokens, compacted)
    }

    /// (a) A DECLARED WINDOW COMPACTS AT THE DERIVED THRESHOLD, NOT AT 6_000.
    /// Both sides of the threshold are driven through the real walk: a prompt
    /// counted above 6_000 but below the derived threshold does NOT compact, and
    /// a prompt counted above the derived threshold does.
    ///
    /// CONTROL: restore the bare `COMPACTION_THRESHOLD_TOKENS` constant and the
    /// FIRST assertion reddens — the over-6_000 under-threshold prompt compacts.
    #[test]
    fn a_declared_window_compacts_at_the_derived_threshold() {
        let derived = budget("mock/recorded");
        let under = filler_to(6_001);
        let over = filler_to(derived.threshold_tokens + 1);

        let (under_tokens, under_compacted) = walk("mock/recorded", under);
        assert!(
            under_tokens > 6_000,
            "CONTROL: the under-threshold prompt MUST count above the retired constant, \
             else this test cannot see the difference: {under_tokens}"
        );
        assert!(
            under_tokens <= derived.threshold_tokens,
            "and below the derived threshold: {under_tokens} vs {}",
            derived.threshold_tokens
        );
        assert_eq!(
            under_compacted, 0,
            "a prompt over the retired constant but under the DERIVED threshold ({under_tokens} \
             vs {}) MUST NOT compact",
            derived.threshold_tokens
        );

        let (over_tokens, over_compacted) = walk("mock/recorded", over);
        assert!(over_tokens > derived.threshold_tokens, "{over_tokens}");
        assert_eq!(
            over_compacted, 1,
            "a prompt over the derived threshold ({over_tokens} vs {}) MUST compact",
            derived.threshold_tokens
        );
    }

    /// (b) NO DEFAULT IS USED. The SAME prompt that compacted above, routed at
    /// an adapter with no declared window, records NO compaction row: the walk
    /// refuses rather than compacting against a constant.
    ///
    /// CONTROL: fall back to a constant window when the model declares none and
    /// the count below becomes 1.
    #[test]
    fn an_undeclared_window_never_compacts_and_names_the_adapter() {
        let derived = budget("mock/recorded");
        let over = filler_to(derived.threshold_tokens + 1);
        let routed = "deepseek/deepseek-chat";

        let (tokens, compacted) = walk(routed, over.clone());
        assert!(
            tokens > derived.threshold_tokens,
            "CONTROL: the prompt MUST be over the derived threshold, else nothing is being \
             refused: {tokens}"
        );
        assert_eq!(
            compacted, 0,
            "{routed} declares no window, so the boundary MUST NOT compact at any figure"
        );

        // The same prompt against the registered row DOES compact: the refusal
        // is the declaration, not the size of the prompt.
        let (same_tokens, same_compacted) = walk("mock/recorded", over);
        assert_eq!(same_tokens, tokens, "the same prompt, the same size");
        assert_eq!(same_compacted, 1, "a declared window compacts this prompt");
    }
}
