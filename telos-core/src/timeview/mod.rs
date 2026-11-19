//! W24 — `timeview`: `format_dur`, markers M1–M4 and the calibration note
//! (`docs/ARCHITECTURE.md` §10, design-synthesis §2).
//!
//! The model sees time only at step boundaries. Markers M1 (turn gap), M2 (tool
//! duration), M3 (in-flight digest) and M4 (child completion) are appended to
//! **turn tails and tool suffixes only** and MUST NOT enter the frozen prompt
//! prefix — a marker that changes a prefix hash is a cache break caused by the
//! harness. `format_dur`, the marker text and the note are **Named trust**
//! (`docs/PROOF.md`); the append-only boundary is the tested contract.
//!
//! W03′ renders this through the frozen interface: [`Marker`],
//! [`render_marker`], [`format_dur`], [`compose_turn`] and
//! [`calibration_note`]. Their signatures are the interface and MUST stay
//! stable for the TUI consumer.

use serde::{Deserialize, Serialize};

/// The calibration note appears only once a stratum has at least this many
/// scored samples (design-synthesis §2).
pub const CALIBRATION_MIN_N: u64 = 10;

/// How often (in scored samples) the calibration note may be re-published.
pub const CALIBRATION_THROTTLE_N: u64 = 10;

/// A step-boundary time marker. Only these four exist; live timers are
/// TUI-only and a model MUST NOT be shown time mid-generation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "marker")]
pub enum Marker {
    /// M1 — the gap before this turn.
    TurnGap { gap_us: i64 },
    /// M2 — one tool's monotonic duration.
    ToolDuration { name: String, duration_us: i64 },
    /// M3 — a coalesced in-flight digest.
    InFlight { running: u32, queued: u32 },
    /// M4 — a child stream completed.
    ChildComplete {
        child: String,
        ok: bool,
        duration_us: i64,
    },
}

/// Human-readable duration. Named trust (formatting only); `0` is a measured
/// zero, distinct from a caller's `None` (unknown).
pub fn format_dur(us: i64) -> String {
    if us < 1_000 {
        format!("{us}us")
    } else if us < 1_000_000 {
        format!("{:.1}ms", us as f64 / 1_000.0)
    } else if us < 60_000_000 {
        format!("{:.1}s", us as f64 / 1_000_000.0)
    } else if us < 3_600_000_000 {
        format!("{}m{}s", us / 60_000_000, (us % 60_000_000) / 1_000_000)
    } else {
        format!(
            "{}h{}m",
            us / 3_600_000_000,
            (us % 3_600_000_000) / 60_000_000
        )
    }
}

/// The canonical marker line appended to a turn tail / tool suffix.
pub fn render_marker(marker: &Marker) -> String {
    match marker {
        Marker::TurnGap { gap_us } => format!("[M1 turn-gap {}]", format_dur(*gap_us)),
        Marker::ToolDuration { name, duration_us } => {
            format!("[M2 tool {name} {}]", format_dur(*duration_us))
        }
        Marker::InFlight { running, queued } => {
            format!("[M3 in-flight running={running} queued={queued}]")
        }
        Marker::ChildComplete {
            child,
            ok,
            duration_us,
        } => format!(
            "[M4 child {child} {} {}]",
            if *ok { "ok" } else { "fail" },
            format_dur(*duration_us)
        ),
    }
}

/// A composed turn: the frozen prefix is returned byte-identical to its input,
/// and markers live only in the tail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedTurn {
    pub frozen_prefix: Vec<String>,
    pub tail: String,
}

/// Where a marker is allowed to sit (`docs/ARCHITECTURE.md` §10): a turn tail or
/// a tool suffix. It MUST NOT enter the frozen prompt prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerSlot {
    TurnTail,
    ToolSuffix,
}

/// A marker attempted in a slot it is not allowed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementError {
    WrongSlot { marker: MarkerSlot },
}

/// The one legal slot per marker: M2 (tool duration) belongs to the tool
/// suffix; M1/M3/M4 are turn-tail markers.
pub fn marker_slot(marker: &Marker) -> MarkerSlot {
    match marker {
        Marker::ToolDuration { .. } => MarkerSlot::ToolSuffix,
        _ => MarkerSlot::TurnTail,
    }
}

/// Append markers to a tool result suffix. Only [`MarkerSlot::ToolSuffix`]
/// markers are accepted; a turn-tail marker is a typed refusal rather than a
/// silently misplaced line.
pub fn compose_tool_suffix(tool: &str, markers: &[Marker]) -> Result<String, PlacementError> {
    for marker in markers {
        let slot = marker_slot(marker);
        if slot != MarkerSlot::ToolSuffix {
            return Err(PlacementError::WrongSlot { marker: slot });
        }
    }
    let rendered: Vec<String> = markers.iter().map(render_marker).collect();
    if rendered.is_empty() {
        Ok(tool.to_string())
    } else {
        Ok(format!("{tool}\n{}", rendered.join("\n")))
    }
}

/// Append markers (and an optional calibration note) to a turn tail. The prefix
/// blocks are copied verbatim; a marker MUST NOT be inserted into them.
pub fn compose_turn(
    prefix_blocks: &[String],
    markers: &[Marker],
    note: Option<&str>,
) -> ComposedTurn {
    let frozen_prefix = prefix_blocks.to_vec();
    let mut tail = String::new();
    for marker in markers {
        if !tail.is_empty() {
            tail.push('\n');
        }
        tail.push_str(&render_marker(marker));
    }
    if let Some(note) = note {
        if !tail.is_empty() {
            tail.push('\n');
        }
        tail.push_str(note);
    }
    ComposedTurn {
        frozen_prefix,
        tail,
    }
}

/// The calibration note: only when a stratum has `n >= 10` scored samples, and
/// throttled to at most once per ten further samples.
pub fn calibration_note(
    n: u64,
    typical_factor: Option<f64>,
    last_published_n: Option<u64>,
) -> Option<String> {
    if n < CALIBRATION_MIN_N {
        return None;
    }
    let typical_factor = typical_factor?;
    if let Some(last) = last_published_n {
        if n.saturating_sub(last) < CALIBRATION_THROTTLE_N {
            return None;
        }
    }
    Some(format!(
        "time estimates: n={n} typical_factor={typical_factor:.2}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks() -> Vec<String> {
        vec!["system".to_string(), "tools".to_string()]
    }

    fn markers() -> Vec<Marker> {
        vec![
            Marker::TurnGap { gap_us: 90_000_000 },
            Marker::ToolDuration {
                name: "bash".into(),
                duration_us: 1_500,
            },
            Marker::InFlight {
                running: 2,
                queued: 1,
            },
            Marker::ChildComplete {
                child: "c1".into(),
                ok: false,
                duration_us: 2_500_000,
            },
        ]
    }

    /// C-T4 golden — the fixed-mono_us marker rendering.
    #[test]
    fn marker_goldens_at_fixed_mono_us() {
        assert_eq!(format_dur(500), "500us");
        assert_eq!(format_dur(1_500), "1.5ms");
        assert_eq!(format_dur(2_500_000), "2.5s");
        assert_eq!(format_dur(90_000_000), "1m30s");
        assert_eq!(format_dur(3_700_000_000), "1h1m");

        let rendered: Vec<String> = markers().iter().map(render_marker).collect();
        assert_eq!(
            rendered,
            vec![
                "[M1 turn-gap 1m30s]",
                "[M2 tool bash 1.5ms]",
                "[M3 in-flight running=2 queued=1]",
                "[M4 child c1 fail 2.5s]",
            ]
        );
    }

    /// C-T4 boundary — adding markers MUST leave the frozen prefix bit-identical
    /// (a marker in the prefix is a harness-caused cache break).
    #[test]
    fn marker_boundary_keeps_prefix_frozen() {
        let before = blocks();
        let composed = compose_turn(&before, &markers(), Some("note"));
        assert_eq!(composed.frozen_prefix, before, "prefix must be unchanged");
        for marker in &markers() {
            let text = render_marker(marker);
            assert!(
                !composed.frozen_prefix.iter().any(|b| b.contains(&text)),
                "marker entered the frozen prefix: {text}"
            );
            assert!(
                composed.tail.contains(&text),
                "marker missing from tail: {text}"
            );
        }
    }

    /// The tool suffix is the other legal placement; a turn-tail marker there is
    /// refused, and a suffix never enters the frozen prefix.
    #[test]
    fn tool_suffix_placement_is_enforced() {
        let tool = Marker::ToolDuration {
            name: "bash".into(),
            duration_us: 1_500,
        };
        assert_eq!(marker_slot(&tool), MarkerSlot::ToolSuffix);
        assert_eq!(
            marker_slot(&Marker::TurnGap { gap_us: 1 }),
            MarkerSlot::TurnTail
        );
        let suffix = compose_tool_suffix("bash: ok", std::slice::from_ref(&tool)).expect("suffix");
        assert_eq!(suffix, "bash: ok\n[M2 tool bash 1.5ms]");
        assert!(compose_tool_suffix("bash: ok", &[Marker::TurnGap { gap_us: 1 }]).is_err());

        // The suffix is not part of the frozen prefix.
        let before = blocks();
        let composed = compose_turn(&before, &[], None);
        assert_eq!(composed.frozen_prefix, before);
        assert!(!composed.frozen_prefix.iter().any(|b| b.contains(&suffix)));
    }

    /// The calibration note is gated at n >= 10 and throttled.
    #[test]
    fn calibration_note_is_gated_and_throttled() {
        assert_eq!(calibration_note(9, Some(1.5), None), None);
        assert_eq!(
            calibration_note(10, Some(1.5), None).as_deref(),
            Some("time estimates: n=10 typical_factor=1.50")
        );
        // Throttled: fewer than ten further samples since the last note.
        assert_eq!(calibration_note(14, Some(1.5), Some(10)), None);
        assert!(calibration_note(20, Some(1.5), Some(10)).is_some());
        // Unknown typical factor: no note, even at n >= 10.
        assert_eq!(calibration_note(50, None, None), None);
    }
}
