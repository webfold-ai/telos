# Peregrine/telos governance adapter for Pi

## Status (2026-12-17)

The adapter's TypeScript source is **back in this repository**: `extensions/peregrine-governance/`
(`index.ts`, and until item 653 `rules.ts`) and `tests/peregrine-governance/` (the post-tool seam's proof). It had been
removed by the TypeScript drop (#64, merged 2026-11-28), which left the fleet's hook as hand-installed,
untracked source: live installations ran the copy under `~/.pi/agent/extensions/peregrine-governance/`
that no repository held, so it could not be reviewed, tested, deployed or ported. The Harness-policy
project's T7 (the Galvanize unit) cannot deploy an extension that exists in no repository, which is why
the source was restored (Harness-policy T4, Operately `t4-consumers-read-the-the-HRFe7bhXhY9afoADv6xiFL`).

**Provenance.** The restored files are a read-only copy of the installed adapter taken on 2026-12-17:
`index.ts` sha256 `b825a9209a6a46788483defcdd82b4ebb247c592a4bafa31a506dca6b2a69254` (mtime 2026-11-29),
`rules.ts` sha256 `5c5578b864c2933e5e48478ec36c5a5b690cf57c06b0305b1748c025fc8b50e5` (mtime 2026-11-22) —
the identity the M0 inventory recorded. The copy is verbatim except for:

* four private-shape defaults a public tree cannot carry, each now environment-only: `PEREGRINE_SEAM_BIN`
  (the `harness check` binary; the installed copy named a home path - here `telos-hook` on `PATH`),
  `OPERATELY_URL` (the installed copy named a private host - here it must be set, and an unset one fails
  closed through the existing "could not be reached" path), and `HOME`'s fallback in both files;
* the `tool_result` handler added beside `tool_call` (below), which the installed copy predates.

The installed copy on a host is therefore NOT this file until the deployment (T7's unit) carries it;
nothing installs it by hand. The restored file's own sha256 is in the restoring PR.

**The rules are Rust now (Operately item 653).** The owner's ruling is Rust, no TypeScript
(e16753, 18 Dec): every rule `rules.ts` held - the task binding, the write boundary, the lane,
commit and completion-claim rules, the read-only allowance - is implemented in telos-hook
(`telos-hook/src/harness/pi_floors.rs`, `binding.rs`) and run by `telos-hook harness pi-floor`.
`rules.ts` is deleted and `index.ts` is the loader: it registers the binding tool, renders the
prompt, and execs the hook for the pre-tool and post-tool phases. This document remains the
contract the adapter and its callers must satisfy.

## The seam contract (load-bearing)

The policy seam is one command:

```
telos-hook harness pi-floor --tool <TOOL> --input <JSON>
```

`harness pi-floor` is `harness check` (the policy seam: read floor, policy in force, destructive
half, owner floor, preflights, edit target) plus the adapter's workflow floors. `check` alone is
what the floor tables drive; the adapter calls `pi-floor`.

It answers with one JSON object on stdout:

```json
{"decision": "allow"}
{"decision": "deny", "reason": "[secrets-floor] blocked (secret-path): `~/.ssh/id_rsa` is a credential directory."}
```

and — as of the read floor (`webfold-ai/telos#39`) — it **exits 2 on a deny**.

Three rules, and the third is the one that is easy to get wrong:

1. **A refusal must never become an allow.** `execFile` rejects on a non-zero exit, so a refusal
   arrives as a *thrown error*. A caller that swallows the error into "no verdict" has turned a
   denial into a permission — the seam said no and the tool ran anyway. Read the verdict from
   stdout on the error path.
2. **Only an expressed refusal is a refusal, except a timeout.** A verdict of `deny` — on exit 0
   *or* exit 2 — is a deny. An `allow` verdict on exit 0 is an allow. A seam that is **absent**
   (spawn failure) or **cannot answer** (an older binary without `harness pi-floor`, a crash)
   returns *no verdict*, and the caller's own built-in rules decide. A seam that **ran out of
   time** is different: the floors did not finish judging, so the call is REFUSED (item 653
   review) and the adapter records the cause (`rule: harness-seam`, `class: timeout`) at the
   hook's audit path. No verdict is not an allow.
3. **A refusal names the path or the variable, never the content.** A message that leaks a fragment
   of the secret is worse than no message.

## The post-tool seam (the output-redaction seam's Pi row)

Every tool result is redacted before the model's next request is built and before the transcript writer
sees it (telos `docs/OUTPUT-REDACTION.md`: no credential reaches a model's context or a session transcript).
On Pi the only way a result reaches the redaction function is an extension's `tool_result` handler, so the
adapter registers one beside its `tool_call` handler:

```ts
pi.on("tool_result", async (event, ctx) => {
	const envelope = { tool_name: event.toolName, tool_call_id: event.toolCallId, is_error: event.isError, result: event.content, details: event.details };
	// -> `telos-hook post-tool` with the envelope on stdin (spawnSync, 5 s, the event's abort signal; the
	//    spawn, the exit status, the stdout, the parse and the shape are ONE fail-closed path)
	// <- the same envelope with every string leaf redacted and a `redactions` count
	return { content: redacted.result, details: redacted.details };
});
```

The entry it calls is `telos-hook post-tool` (`TELOS_HOOK_BIN`, else `telos-hook` on `PATH`), the hook's
post-tool phase: `conduit_redact::redact_output` over every string leaf of the envelope (the terredactal
secret classes, entropy, the vendored corpus, provider prefixes, DSNs, credential assignments, URL
userinfo). Replacing `content` without returning `structuredContent` drops the structured content, which
may no longer match: the fail-closed direction. **There is no pass-through case.** The spawn, the exit
status, the stdout read, the JSON parse and the shape of the answer are one path, and ANY of {the hook is
absent, it exits non-zero, it answers nothing, it answers non-JSON, it answers JSON without the redaction
fields (`result`, `redactions`), it does not answer within 5 s, the call is aborted} destroys the result and
returns `[REDACTED] the tool result could not be redacted: <reason>`, writing one audit line
(`rule: output-redaction`) whose `class` names the cause: `hook-absent`, `hook-exit-<n>`, `hook-empty`,
`hook-non-json`, `hook-no-fields`, `hook-timeout`, `hook-aborted` (item 637 review, G1). The class is read
from what the hook DID - its exit status and its stdout - never from the error of our own stdin write: a
hook that exits before reading the payload (the installed 2026-12-13 `telos-hook`, which has no post-tool
phase: exit 0, empty stdout) is `hook-empty`, not a spawn failure. No environment switch turns the seam off.

**The proof** (`tests/peregrine-governance/post-tool-seam.test.ts`, a scratch Pi profile - a temporary
agent dir, session dir and HOME; never the owner's): a fake model served from inside the profile on loopback
(no network) asks for one `bash` call whose OUTPUT carries a synthetic GitHub-shaped token assembled at run
time; the session file Pi writes and the next request the model receives hold **0** occurrences of the
token and the `[REDACTED]` marker; the same profile without the adapter holds the token in both (the
mutation control, which is what proves the two assertions measure the seam). Each failure mode above is a
row of the same file: a stand-in hook beside the profile answers `post-tool` one way (absent path, exit 1,
empty, non-JSON, JSON without the fields, a 30 s sleep the 5 s timeout kills) and hands `harness check` to
the real binary; in every row the token is gone from the model-visible result and the transcript, the marker
says why, and the record's class is the mode's. With the handler as it was before the fix (the parse outside
the fail-closed path) that test is red; after it, green. The same proof, as a Rust
integration test against the real `telos-hook` binary with the handler as a reference extension, is
telos's `telos-hook/tests/pi_redaction_path.rs`. The test needs `PI_NODE`, `PI_CLI` and `TELOS_HOOK_BIN`
and says so, passing vacuously without them.

### Host state, stated plainly

The deployed `intent` binary on the current host predates `harness check`: it prints usage and
answers nothing, so the floor is **inert** there. Two changes are needed before it is live, and
the order does not matter only because rule 2 is honoured — an unanswering seam returns "no
verdict" and the built-in rules keep working:

- point the seam at a binary that has `harness check` (`PEREGRINE_HARNESS_BIN` / `TELOS_HARNESS_BIN`),
  and
- make the caller read the verdict on the error path (rule 1).

## Installation (for the installed copy)

Install the **whole directory** under the Pi agent's `extensions/` directory. For the normal Pi
home the result is:

```
~/.pi/agent/extensions/peregrine-governance/index.ts
```

`rules.ts` is deleted (item 653): the rules are in the hook. Remove the installed `rules.ts` and
the previous `intent-governance.ts` / `intent-rules.ts` entry points only after backing them up
outside the discovery directory; loading both versions would register duplicate enforcement. Do
not bulk-copy this repository's other extension files into a live Pi installation.

The binding is `~/.pi/state/peregrine-governance/binding.json`, read and written by the hook
(`telos-hook harness bind` / `harness binding`), keyed by session. A new session must bind its own
task; an old binding is not automatically copied from the retired name. The hook checks session
identity when loading a binding. `PEREGRINE_HARNESS_BIN` and `TELOS_HARNESS_BIN` take precedence
over the legacy `INTENT_HARNESS_BIN`; the existing `intent` executable remains a compatibility
default until that binary is renamed on the deployment host. Operator banners and enforcement
messages use Peregrine/telos, not the retired product name.

Task: `integrate-security-and-FIETcr1LrbJOZQxdfetdCc`.
