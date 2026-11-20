# Intent — recurring issues

The pattern log, not the bug tracker. Evidence, not normative (`docs/RFC-KEYWORDS.md` §4): every entry MUST link the normative rule and its gate. One entry per **class** of failure that hit twice or
cost real time; each entry names the rule that prevents the next occurrence. One-off bugs live
in the PR that fixed them. Freshness is gated: every entry links the check that enforces it
(`docs/LESSONS.md`, `scripts/gates.py`).

| Pattern | Symptom | Resolution | Rule / gate |
|---|---|---|---|
| Phantom manifests | CI builds packages that do not exist (syndesi `-p gateway-ast-index` vs members `["."]`) | compare CI targets against the workspace before merging | `gates.py::manifest_truth` |
| Gate measures itself | a timing/quality gate is affected by its own instrumentation (apeiron `cf94f81`) | `#[inline(never)]`/controls; every gate declares its mutation | `gates.py --controls` |
| Doc rot | maps and handovers describe a repo that no longer exists | stale banners must name the superseding document | `gates.py::docs_paths` |
| Floating deps | a build silently follows a moving branch or a dead monorepo | full-rev pins; deny known-dead paths | `gates.py::pins` |
| Unattributed state | the basis is a dirty worktree, not a commit | candidate worktrees must be committed and clean before evaluation | eval refuses (W06) |
