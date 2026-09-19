// Telos — default-permit Cedar policy for callers outside margin's money
// domain (e.g. syndesi's coding-agent tool calls). margin.cedar's hard
// forbids (attribution method, stop-conditions/rollback, counterparty
// screening) are about paid, real-world-effecting actions; a `read`/`bash`
// tool call has none of those concepts, so denying on their absence would
// deny everything. This ruleset permits by default and denies only what it
// is explicitly told to deny.
//
// Known limitation, not fixed here: `PolicyEngine::eval_cedar` (Rust) hard-
// codes the entity types `Margin::Agent`/`Margin::Capability` regardless of
// caller — a caller-neutral entity schema is Phase 2+ work (see
// engine.rs's `eval_cedar` doc comment). This file uses those same type
// names purely because the Rust code requires it; it does not imply the
// caller is margin.

permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
);

// Callers add their own explicit forbids for specific resource names as
// their real policy needs emerge. No forbid rules ship here by default —
// an empty forbid set on a permit-by-default ruleset is not a bypass, it is
// the honest statement that no denial rule has been written yet.
