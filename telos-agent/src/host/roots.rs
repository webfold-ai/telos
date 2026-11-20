//! the three root concepts as ONE value type.
//!
//! [`SessionHost`](super::SessionHost) carried one `work_dir: PathBuf` doing five
//! jobs: the current directory, the only attached root, the whole exploration
//! scope, the project identity (notes, memory, spill, MCP, grants, children)
//! and the transcript scrub prefix. This module names the first three as
//! fields of one struct and changes no behaviour: every caller still reads the
//! same directory, and every path still resolves under the same root.
//!
//! - [`RootPolicy::cwd`] — the current directory. Where a shell starts, what a
//!   relative spelling joins onto, what the scrub makes transcript-relative, and
//!   (today) the project identity.
//! - [`RootPolicy::roots`] — the roots ATTACHED to the session. Seeded
//!   `vec![cwd]` at the one constructor, so a second root can only arrive by an
//!   explicit act.
//! - [`RootPolicy::scope`] — how far exploration may reach, as a [`Scope`].
//!   Exactly one variant exists today, [`Scope::All`]. An unbounded scope is a
//!   NEW capability and must not arrive by refactor, so there is deliberately
//!   no `Unbounded`/`Anywhere` arm to reach for.
//!
//! **What is not here.** No way to attach a root, no way to widen the scope, and
//! no second implementation of containment: [`RootPolicy::resolve`] delegates to
//! [`crate::tools::path_jail::resolve_within_roots`], which delegates to
//! `resolve_within` — the single containment owner TRUST #2 names. The day the
//! delegate consults every attached root instead of only the cwd, [`resolve`]
//! admits paths under the second root with no change here.
//!
//! [`resolve`]: RootPolicy::resolve

use std::fmt;
use std::path::{Path, PathBuf};

/// How far an exploration may reach.
///
/// One variant, and the variant is a LIST: the reachable world is named, not
/// implied. A `Scope` that can say "everywhere" would make the reachable world
/// unrepresentable in a read of this type, so such an arm is a separate row with
/// its own control — not a line added here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// These roots are in scope, and nothing else is.
    All(Vec<PathBuf>),
}

impl Scope {
    /// The roots this scope names, in declaration order.
    pub fn roots(&self) -> &[PathBuf] {
        match self {
            Self::All(roots) => roots,
        }
    }
}

/// Why the root policy refused a path. Typed, so a caller matches on the CAUSE
/// instead of parsing the text of a [`String`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootRefusal {
    /// The requested path lies outside every root in scope. Carries the two
    /// values a reader needs to act on it: what was asked for, and the current
    /// directory it was resolved against.
    OutsideAllRoots { requested: PathBuf, cwd: PathBuf },
}

impl fmt::Display for RootRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutsideAllRoots { requested, cwd } => write!(
                f,
                "path jail: {requested:?} is outside every root in scope (cwd {})",
                cwd.display()
            ),
        }
    }
}

impl std::error::Error for RootRefusal {}

/// The three concepts a session's file access needs, as one value.
///
/// Constructed once per session by [`RootPolicy::new`], which seeds the roots
/// from the cwd alone. There is no mutator: attaching a root or widening the
/// scope is a capability decision, and it arrives with the row that earns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootPolicy {
    cwd: PathBuf,
    roots: Vec<PathBuf>,
    scope: Scope,
}

impl RootPolicy {
    /// The one constructor: the current directory is also the only attached
    /// root and the whole scope.
    pub fn new(cwd: &Path) -> Self {
        let roots = vec![cwd.to_path_buf()];
        Self {
            cwd: cwd.to_path_buf(),
            scope: Scope::All(roots.clone()),
            roots,
        }
    }

    /// The current directory: where a relative path joins, where a shell starts,
    /// and what the transcript scrub makes paths relative to.
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// The roots attached to this session. One entry today.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// How far exploration may reach.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Resolve `requested` inside this policy, or say why it could not be.
    ///
    /// The scope decides whether the delegate runs at all; the delegate
    /// ([`crate::tools::path_jail::resolve_within_roots`]) owns containment.
    /// A refusal is [`RootRefusal::OutsideAllRoots`] — typed, carrying the
    /// request and the cwd it was resolved against — never an opaque text a
    /// caller has to match on.
    pub fn resolve(&self, requested: &str) -> Result<PathBuf, RootRefusal> {
        match &self.scope {
            Scope::All(_) => crate::tools::path_jail::resolve_within_roots(self, requested)
                .map_err(|_| RootRefusal::OutsideAllRoots {
                    requested: PathBuf::from(requested),
                    cwd: self.cwd.clone(),
                }),
        }
    }

    /// Attach a second root, for the control only.
    ///
    /// `#[cfg(test)]` on purpose: a second attached root is a CAPABILITY, and the
    /// production path MUST NOT be able to acquire one by this route. The
    /// control below is the evidence that the field means what it says; the row
    /// that attaches roots for real ships its own constructor and its own
    /// approval.
    #[cfg(test)]
    pub(crate) fn seeded(cwd: &Path, extra: &[&Path]) -> Self {
        let mut roots = vec![cwd.to_path_buf()];
        roots.extend(extra.iter().map(|p| (*p).to_path_buf()));
        Self {
            cwd: cwd.to_path_buf(),
            scope: Scope::All(roots.clone()),
            roots,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("intent-roots-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("mkdir");
        p
    }

    /// The one constructor attaches the cwd and nothing else, and the scope
    /// names exactly the attached roots — the invariant the second root will
    /// have to keep.
    #[test]
    fn the_constructor_attaches_the_cwd_and_nothing_else() {
        let cwd = dir("seed");
        let policy = RootPolicy::new(&cwd);
        assert_eq!(policy.cwd(), cwd.as_path());
        assert_eq!(
            policy.roots(),
            std::slice::from_ref(&cwd),
            "one attached root today"
        );
        assert_eq!(
            policy.scope().roots(),
            policy.roots(),
            "the scope names the attached roots; nothing narrows it yet"
        );
    }

    /// Containment through the policy is containment through the jail: a path
    /// inside the cwd resolves, an escape is refused with the TYPED reason.
    ///
    /// This is the control that can fail today. It reddens if `resolve` ever
    /// answers a path the jail refused — for instance by returning the cwd
    /// unconditionally — so the refusal below is checked, not assumed.
    #[test]
    fn an_escape_is_refused_with_the_typed_reason() {
        let cwd = dir("escape");
        let policy = RootPolicy::new(&cwd);
        let inside = policy.resolve("a.txt").expect("inside the cwd");
        assert!(inside.starts_with(std::fs::canonicalize(&cwd).expect("canon")));

        let refused = policy
            .resolve("../../etc/passwd")
            .expect_err("an escape is refused");
        assert_eq!(
            refused,
            RootRefusal::OutsideAllRoots {
                requested: PathBuf::from("../../etc/passwd"),
                cwd: cwd.clone(),
            },
            "the refusal carries the request and the cwd, so no text is parsed"
        );
        assert_eq!(
            refused.to_string(),
            format!(
                "path jail: \"../../etc/passwd\" is outside every root in scope (cwd {})",
                cwd.display()
            ),
            "the rendered reason a caller prints"
        );
    }

    /// **A capability this land does NOT grant: registered and IGNORED.** Seeds two
    /// roots, asks for a file that exists only under the second, and requires the
    /// resolved path to be that file.
    ///
    /// It is IGNORED, not a control: Land 1 changes NO behaviour by construction
    /// (`resolve_within_roots` delegates to `resolve_within(&roots.cwd(), ..)`), so
    /// a test asserting the second root RESOLVES cannot pass without a running test
    /// failing for every other lane. Land 1's control is its inverse — the existing
    /// `path_jail` suite and the fragment differential fixture both run through the
    /// new delegate unchanged, which is what "no behaviour change" means. The land
    /// that GRANTS multi-root owes this assertion and un-ignores it.
    #[test]
    #[ignore = "a root is attached and NAMED and not yet consulted: the multi-root resolve is a later land"]
    fn a_second_attached_root_resolves_and_never_falls_back_to_the_cwd() {
        let cwd = dir("two-cwd");
        let second = dir("two-second");
        std::fs::write(second.join("b.txt"), "x").expect("write");
        let want = std::fs::canonicalize(second.join("b.txt")).expect("canon");

        let policy = RootPolicy::seeded(&cwd, &[second.as_path()]);
        assert_eq!(policy.roots().len(), 2, "two attached roots");
        let got = policy
            .resolve(want.to_string_lossy().as_ref())
            .expect("the second attached root resolves");
        assert_ne!(
            got,
            policy.cwd().to_path_buf(),
            "resolve MUST NOT fall back to the cwd"
        );
        assert_eq!(
            got, want,
            "resolved under the root that matched, not the cwd"
        );
    }
}
