//! Ring-0 frame admission core — the oracle relay's only way to accept a
//! worker frame (`docs/PROOF.md` §1, `docs/TRUST.md` #16,
//! `docs/EVOLVER.md` D13).
//!
//! The trusted relay admits a worker frame only when it is the *unique
//! authenticated response to the outstanding request*. That policy lives here
//! as a pure, total function over integer/bool state so it can be
//! Aeneas-refined and mutation-controlled, rather than as inline branches in
//! the I/O loop. The wire/authentication primitive (the Ring-2 tag) is an
//! **encoding boundary**: this core decides *given* `tag_ok`; it does not
//! compute the tag.

use telos_pure_core::pure_core;

/// The verdict for one frame on the post-ready response channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameVerdict {
    /// The frame is the authenticated response to the outstanding request.
    Admitted,
    /// No request is outstanding: an unsolicited frame.
    Unsolicited,
    /// The frame answered a request other than the outstanding one.
    StaleId,
    /// The frame's authentication tag did not match the outstanding request.
    Unauthenticated,
}

/// Admit a frame iff a request is outstanding, the frame id equals that
/// request's id, and the frame's authentication tag is valid.
///
/// Total over every input: every non-`Admitted` outcome is a typed refusal, so
/// an ill-formed or forged frame can never be read as "no verdict" or as a
/// pass. The only `Admitted` branch is the unique conjunction.
#[pure_core]
pub fn admit_frame(outstanding: Option<u64>, frame_id: u64, tag_ok: bool) -> FrameVerdict {
    match outstanding {
        None => FrameVerdict::Unsolicited,
        Some(expected) if frame_id != expected => FrameVerdict::StaleId,
        Some(_) if !tag_ok => FrameVerdict::Unauthenticated,
        Some(_) => FrameVerdict::Admitted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The register property: `Admitted` holds for exactly one input shape.
    #[test]
    fn admitted_iff_outstanding_matching_id_and_tag() {
        for outstanding in [None, Some(1), Some(2)] {
            for id in [1_u64, 2, 3] {
                for tag_ok in [false, true] {
                    let verdict = admit_frame(outstanding, id, tag_ok);
                    let expect = outstanding == Some(id) && tag_ok;
                    assert_eq!(
                        verdict == FrameVerdict::Admitted,
                        expect,
                        "{outstanding:?} id={id} tag_ok={tag_ok}"
                    );
                }
            }
        }
    }

    /// Mutant control paired with the register row: dropping the authentication
    /// conjunct (`tag_ok => true`) admits an unauthenticated frame, and the
    /// property above is false of the mutant.
    #[test]
    fn dropping_the_authentication_conjunct_is_observably_wrong() {
        fn mutant(outstanding: Option<u64>, frame_id: u64) -> FrameVerdict {
            match outstanding {
                None => FrameVerdict::Unsolicited,
                Some(expected) if frame_id != expected => FrameVerdict::StaleId,
                Some(_) => FrameVerdict::Admitted,
            }
        }
        assert_eq!(
            admit_frame(Some(7), 7, false),
            FrameVerdict::Unauthenticated
        );
        assert_eq!(mutant(Some(7), 7), FrameVerdict::Admitted);
    }

    #[test]
    fn every_refusal_is_distinct_and_total() {
        assert_eq!(admit_frame(None, 1, true), FrameVerdict::Unsolicited);
        assert_eq!(admit_frame(Some(1), 2, true), FrameVerdict::StaleId);
        assert_eq!(
            admit_frame(Some(1), 1, false),
            FrameVerdict::Unauthenticated
        );
        assert_eq!(admit_frame(Some(1), 1, true), FrameVerdict::Admitted);
    }
}
