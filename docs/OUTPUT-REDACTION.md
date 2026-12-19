# Output redaction at the tool-result seam (seam A: telos)

Status: normative for this seam. The one rule is
`output-redaction-rule.md` (the owner's order of 17 Dec 2026: "implement it. in telos. in
ai-gateway, in our observability pipeline, in langwatch fork"); this file is telos's row of it.

## The rule

No credential reaches a model's context, a session transcript, a gateway log, an observability
store or a published artefact. Every one of those seams passes its text through ONE redaction
function before the text leaves the process. In this repository that function is
`conduit_redact::redact_output` (and its JSON-aware and auto-dispatch forms), in `conduit/redact`.
Nothing else reimplements a detector.

The function is terredactal's secret detector (`pii-core`, its `API_KEY` / `JWT` / `PRIVATE_KEY`
/ `SECRET` classes only - its PII classes are a different policy) plus the layers conduit already
carried (entropy, the vendored betterleaks corpus, provider prefixes, DSNs, credential
assignments) plus the output URL rule:

```
scheme://user:secret@host   ->   scheme://[REDACTED]@host
```

The host, port and path survive because the link is the record; the user name and the secret do
not, because the pair is the credential. `Bearer <opaque>` is a provider shape too - the label is
the only evidence an opaque token has.

## The seam

`telos-hook post-tool` is the hook's post-tool phase. It reads a tool-result envelope as JSON on
stdin and writes the same envelope back with the result redacted and a `redactions` count:

```json
{"tool_name":"bash","is_error":false,"result":[{"type":"text","text":"TOKEN=ghp_..."}]}
```

comes back as

```json
{"tool_name":"bash","is_error":false,"result":[{"type":"text","text":"TOKEN=[REDACTED]"}],"redactions":1}
```

Every string field of the envelope is redacted, recursively - `result`, `content`, `stderr`,
`error`, `metadata`, `structuredContent`, a truncation tail, and any field added later. A value
may be a string (bash stdout/stderr, a file read), an array of content blocks, or an object (an
MCP output, codemode's answer); each string leaf is redacted on its own so field names and JSON
structure survive. Unlike the transcript walk, an output seam does not skip `id` or `path` fields
by name - a token does not stop being one in a `path`. Unparseable input is still text and is
redacted flat. There is no pass-through case and no environment switch that disables the seam.

The URL rule has a truncation form: output is routinely capped, so a URL can end mid-userinfo
with no `@` and no host (`$ git clone https://deploy:S3cr3tP4ssw0rd`). That fragment is matched up
to the cut and replaced (`https://[REDACTED]`), while a plain `host:port` is not a secret and is
left alone.

## Harness wiring

The hook names no harness; each harness calls the same command from its post-tool event and
replaces the tool result with `result` before it appends it to the transcript and before the next
model request is built.

| harness | where the hook runs |
|---|---|
| pi | the `peregrine-governance` extension's `tool_result` handler (`event.content` -> `result`, the returned `content` patch <- `result`), next to the existing `tool_call` use of `harness check --runtime pi`. **Named (T4, measured 2026-12-17):** the installed adapter (`~/.pi/agent/extensions/peregrine-governance/index.ts`, 402 lines, the sha256 the inventory records) has no `tool_result` handler (grep: 0 hits); the handler belongs beside `pi.on("tool_call", …)` at its line 358, inside `export default function (pi: ExtensionAPI)`. Nothing inside `telos-hook` can see a Pi tool result, so the change is the adapter's. Its source is in no repository's main: `peregrine-agent`/`peregrine-harness` dropped `extensions/peregrine-governance/` in #64 (2026-11-28) and keeps `docs/peregrine-governance.md` as the contract until a Rust port lands. The handler is therefore specified here as a reference extension, `telos-hook/tests/fixtures/pi-profile/extensions/telos-post-tool-seam/index.ts` (the envelope carries `result`, `details`, `is_error`; `content` and `details` come back from the hook's answer; `structuredContent` is dropped; a hook that cannot run - or exits non-zero, answers nothing, answers non-JSON or JSON without the redaction fields, or times out - destroys the result and writes one record naming the cause, classified from what the hook DID: its exit status and stdout, never from the error of our own stdin write, so the installed 2026-12-13 `telos-hook` (no post-tool phase: exit 0, empty stdout) is `hook-empty` - the review's G1, with each failure mode a test and that installed binary the fixture), and proven on a scratch Pi profile by `telos-hook/tests/pi_redaction_path.rs`: a fake model on loopback asks for one `bash` call whose output carries a synthetic token; the session file and the next request the model receives hold **0** occurrences and the `[REDACTED]` marker; without the handler both hold the token (the mutation control). Filed as [webfold-ai/peregrine-harness#114](https://github.com/webfold-ai/peregrine-harness/pull/114): the adapter's source restored there (a verbatim copy of the installed file except four private-shape defaults, named) with this handler beside `tool_call`, a scratch-profile test with the mutation control, and the contract page's post-tool section. This repository's reference extension stays the test fixture and names that source as the deployed form |
| codex | the deployed hook's post-tool event, the same `telos-hook post-tool` invocation |
| claude | the deployed hook's `PostToolUse` entry in `~/.claude/settings.json`, the same invocation |

The deployment of those entries and the Orca projection (item 64's containment half: userinfo
stripped from `repo list/show`, `project list`, `worktree ps`, and the live registrations cleaned)
are the Harness-policy project's and Orca's rows, not this repository's. This item implements and
proves the seam they call.

## The proof

`telos-hook/tests/output_redaction.rs` (8 tests) and `conduit/redact`'s own suite:

* a synthetic `ghp_` token in a bash result: 0 hits in the model-visible result, 0 hits when the
  result is written to a transcript file and the file is grepped, the `[REDACTED]` marker present;
* a URL with userinfo printed by a CLI: the user name and password gone, the host and path kept,
  the same 0-hit check on the transcript;
* a `Bearer` opaque secret: the same;
* the same seam for bash, read, codemode and MCP result shapes, and the real
  `telos-hook post-tool` binary driven over stdin - the command is wired, not only the library function;
* the mutation control: with the identity function in place of the seam, the token and the
  password survive and no marker appears - the positive tests go red, which is what proves they
  measure the seam;
* no false positives: `telos-hook/tests/fixtures/non-secret-shapes.tsv` holds exactly 200
  non-secret shapes (sha256, git sha, md5, UUID, base64 image digest, lockfile `sha512-`
  integrity, guest-id shapes, version strings, paths, timestamps), each measured twice (flat and
  as a JSON leaf) at **0 redactions**; `conduit/redact/tests/review_shapes.rs` keeps the
  independent review's 87 extra shapes (including a bare unlabelled base64 digest) at
  **0 redactions**; `conduit/redact/tests/ksuid_ids.rs` generates the LangWatch fork's own
  200 KSUID ids (27-character base62, a leading timestamp) and measures **0 of 200
  changed**, while a 27-character base62 word without a timestamp, a 40-character
  unpadded token, a labelled `api_key:` assignment and a URL userinfo are still redacted;
  `conduit/redact/tests/ulid_ids.rs` reads the 200 ULIDs caretaker's own generator prints
  (`fixtures/caretaker-ulids.txt`, the `ulid` crate at the version caretaker's lockfile
  pins) under each of the 16 resource prefixes its id module mints and measures **0 of 200
  changed** per prefix and **0 of 200** bare (416 of the 3200 replaced before the rule),
  while a credential word before a ULID suffix, an unknown prefix and a timestamp outside
  2020..now + 1 day are still replaced;
* an id inside a **compound identifier** is still an id: `conduit/redact/tests/compound_ids.rs`
  reads the LangWatch fork's `local_`-environment ids (`fixtures/langwatch-local-ksuid-ids.txt`,
  1000 ids from the fork's own constructor and its `generate("authzcmd")` path) and every one of
  the 67 resources the fork mints as ids (66 of `resources.ts` plus `authzcmd`, read from the call
  site that mints it; the other two names, `ait` and `invite`, are capability tokens - the token
  class, replaced whole on every seam, `CAPABILITY_TOKEN_REDACTED=720 of 720`) under `local_` at **0 of 200 changed per resource**, and holds the staging shapes -
  `<org>:billing-source`, `custom_role_changed:<event>:<org>:<holder>`, an `authzcmd` command id
  under `lw.authz.grant.attached`, a path, a dotted name, a
  JSON leaf - byte-identical through every seam, while the credential contexts, a credential
  word before a minted resource (`token_project_<suffix>`, `token_authzcmd_<suffix>`), a compound
  of which one segment is a credential (only that segment goes) and a resource the fork does not
  mint are still replaced (the environment is a shape, `[a-z][a-z0-9]{0,15}_`, not a list: the
  fork has no environment enum);
* the mutation controls: with the seam replaced by identity **6** tests go red; with the
  `bearer-token` provider class removed **2** go red; with the terredactal layer removed from the
  output seam **2** go red.

## The record

The runbook row (for the swarm/security runbook, item 35's `docs/sre/`) and the Harness-policy M0
inventory row, both:

> tool output is redacted at the seam; a credential printed by a CLI never reaches a transcript.

The row lives here until the owning repositories carry it: this item writes telos, not the
runbook's repository or the Harness-policy project's inventory.

Nothing is published. No test reads a real credential; every value above is synthetic and
assembled at run time.
