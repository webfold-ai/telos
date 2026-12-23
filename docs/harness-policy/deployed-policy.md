# The deployed policy: what the hook reads, and what writes it (T4; the T6/T7 contract)

Operately: project `harness-policy-by-the-by-EEIhE4lnHq3lXH6gNRHlb6`, task
`t4-consumers-read-the-the-HRFe7bhXhY9afoADv6xiFL` (milestone M1). The design is [`target-architecture.md`](target-architecture.md)
(flow 1, step 7-8 and step 12); the artefact and its change path are caretaker's ([`docs/policy.md`](https://github.com/webfold-ai/caretaker/blob/main/docs/policy.md)).

**The hook embeds no policy data.** At the start of every `telos-hook` process - `gate`, `harness check`, the
MCP server - the reader (`telos-hook/src/policy_reader.rs`) reads the deployed artefact, verifies it through the
crate that signed it (`caretaker-harness-policy`, pinned by revision until caretaker cuts a tag that carries it),
and installs the tables the floors judge by (`telos_harness::policy_tables`): the model pools (R-M), the loop
phrases (R-X), the placement map (R-P), the remote-build record (R-C), the destructive-command classes
(`auth::destructive`), the rule texts an agent reads (`constraints`). A change to any of them is a change to
`policy/harness-policy.toml` in caretaker - a pull request, the forge's review, `caretakerctl policy sign`,
`policy apply` with a receipt - and a deployment; never a rebuild of the hook.

## The deployment directory

A deployment writes ONE directory on the host. It is caretaker's `.caretaker/policy/` layout copied whole, plus a
pointer. It holds NO keys: a signature proves nothing about whose key signed it, so the trusted keys live in the
root-owned anchor (next section), never beside the artefact.

```text
<deployment dir>/current              the pointer (JSON, `caretaker/harness-policy-deployment`, version 1)
<deployment dir>/evidence.jsonl       the signed policy records: the whole stream, every line
<deployment dir>/applied/<sha256>.toml   the bytes in force (content-addressed)
<deployment dir>/signed/<sha256>.toml    the signed bytes: the second witness, so a tamper is named by byte
<deployment dir>/receipts/<polrec_>.json the receipts (advisory: the receipt id the pointer names)
```

The deployment directory is **root-owned, mode 0755, its files 0644 or stricter, no symlinks** - a directory the
agent can write is not a deployment (item 637 review, G3). The reader checks this before it reads the pointer.

The pointer:

```json
{
  "schema": "caretaker/harness-policy-deployment",
  "schema_version": 1,
  "policy_digest": "sha256:…",
  "record_digest": "sha256:…",
  "receipt_id": "polrec_…",
  "applied_at": "2026-12-17T20:30:57.259219221+00:00",
  "signed_by": "ed25519:…"
}
```

`policy_digest` is SHA-256 of the artefact's exact bytes; `record_digest` SHA-256 of the signed `applied` record
line in the stream; `applied_at` the record's own `ts`; `signed_by` the key that signed it. The pointer is the
deployment's statement of which applied artefact is in force; everything it says is checked against the stream.

**Where the hook looks.** `TELOS_POLICY_DIR` when set - and then nowhere else; an explicit path that names nothing
is a missing policy, not an undeployed host. Else `/etc/telos/deployed-policy` only. There is no user path: a
deployment under `$HOME` would be the agent's to write, so before fix round 1 an agent's own signed deployment was
read as deployed (the review's G3).

## The trust anchor

The trusted keys are the `*.pem` files (the stem is the key id) in ONE fixed directory, **`/etc/telos-policy/keys`**
- root-owned, 0755; every key a plain root-owned file, 0644 or stricter, no symlink - the interim form of the
directory T7's unit manages. Nothing selects it: no variable (the `TELOS_POLICY_KEYS_DIR` of the first cut is
gone), no deployment-directory `keys/` (refused by name, `keys-in-deployment`), no user path. Only root places a
key there; the owner decides whose key is trusted by placing it. A key the agent generated, an artefact the agent
signed and deployed with the hook's own deployer, and a `keys/` copied beside it, are refused - the compiled-in
floors hold meanwhile (the proof's agent row: kimi's absolute ban stays, R-C stays strict).

## What the reader verifies, and the three outcomes

Against the trusted keys, through `caretaker_harness_policy::load` (the same call `caretakerctl policy load
--digest` makes): every line of the stream is a policy record signed by a trusted key; every record links to its
predecessor by digest; the applied record for the pointer's digest exists; its copy under `applied/` hashes to the
digest the record names, and the `signed/` copy still does (a copy that is not the signed bytes is named by its
first differing byte - the offset, the signed byte, the found byte); the bytes parse strictly under the schema.
Then the pointer against what was verified: the record digest, and the receipt id when the receipts name one.

| outcome | when | what the hook does |
|---|---|---|
| **deployed** | verified | installs the artefact's tables; every owner-floor refusal says `[policy in force: the deployed artefact <digest> (receipt <polrec_…>, applied <ts>, signed by <key>), read from <dir>]` |
| **bootstrap** | no deployment directory exists anywhere and none was named | the compiled-in tables (`pools.toml`, `LOOP_PHRASES`, the documentation placement map, the strict default, `BOOTSTRAP_DESTRUCTIVE`, `RULES`) stay in force, and every refusal says so: `[policy in force: the compiled-in bootstrap tables; no deployed policy was found at <paths>]`. This is a host the deployment has not reached yet - the one case the compiled-in copies exist for |
| **closed** | a deployment exists and cannot be verified: `deployment-missing` (an explicit path that is not there), `deployment-unreadable`, `keys-in-deployment` (a `keys` entry beside the artefact), `deployment-untrusted` (the directory is not root's, or its mode is looser than 0755), `deployment-missing-pointer`, `pointer-invalid`, `pointer-stale` (the pointer names an applied record other than the stream's last), `pointer-mismatch`, `anchor-untrusted` (the anchor directory or one of its keys is not root's, not plain, or too loose - or it holds no `*.pem`), `unsigned-record`, `unknown-signing-key`, `bad-signature`, `chain-broken`, `not-applied`, `copy-missing`, `tampered-artefact`, `schema-invalid` | nothing is installed; every call the floors judge - an edit or write, or any tool carrying a command - is refused with `[policy] closed: the deployed policy at <dir> cannot be verified (<reason>): <detail>`. A pure read (no command, no written text) still passes the read floor and is allowed: it carries nothing the policy judges |

Fail closed is for a deployment that exists. The bootstrap tables are not a fallback for a broken deployment:
a host whose policy was tampered with, or signed by a key nobody trusts, refuses work until a verified policy is
deployed, and the refusal says which byte or which key.

`telos-hook policy status [--json]` prints the outcome, the policy (digest, receipt, record, key, path), and the
tables in force (the pools, the phrase count, the rule ids, the destructive classes, where the placement map and
the remote-build record came from); exit 2 when closed.

## What each floor reads, and what stays code

| floor | read from the artefact | stays in the binary (the classifier; T6's bundle) |
|---|---|---|
| R-M | `[model_pools]`: the absolute bans, the provider pools, the model entries (state, `until`, `reset`, `lanes`, `reason`) | the operand extraction (`--model`, `-m` on a launcher, the written assignment line), `MODEL_LAUNCHERS` |
| R-X | `[bounded_loops].phrases` - the closed list that is judged | the bound spellings (`max_rounds: N`, `at most N rounds`, ...), the window, the verdict contract |
| R-P | `[placement]`: forbidden networks, bridges, VLAN, segments, guests - parsed by the ONE placement parser from the same JSON shape the hand-placed file uses | the `--net<N>` operand classifier, the deployment-tree write check, the allow file |
| R-C | `[workstation.remote_build]`: the mode (an `advisory` record is honoured: the signature is the authority the owner-placed file's ownership check stood in for), the owner, the routing hints | the workstation recognition, every command list, the session cap |
| destructive-command (Rust half) | `[destructive_commands].classes`: the ten command-position classes (programs, prefixes, argument conditions, markers, redirects) | the segmenting and the command-position rule; the root-target depth rule |
| the rule texts | `[[rules]]` (id, enforcement, text), delivered by `constraints` | the harness constraint shape |

A deployed `documentation` vocabulary is the documentation map: on a recognised workstation R-P is CLOSED under it
exactly as under the compiled-in one (it names no real network), and the refusal says to deploy a `private`
instance. The artefact's documentation instance and telos's `placement.json` differ on purpose in one bridge
(caretaker's `lab-wan` where telos spells the numbered shape; T3's G2): under a deployed policy the deployed
map judges, under bootstrap the compiled-in one does.

## The refusal record

Every refusal - the owner floors', the read floors', the destructive half's, the machine floor's, the preflights',
a closed policy's - is one JSONL line appended to the harness's own state root (`$TELOS_HARNESS_DIR`, else the
`.local/state/telos/harness` under the passwd home of the uid the process runs as; no caller-supplied path variable
selects it, item 824 S2):

```json
{"ts":1766000000,"rule":"R-M","tag":"[owner-floor R-M]","class":null,"tool":"bash","dispatch":"unknown","task":"item-637","item":"item-637","lane":"unknown","host":"<host>","policy":{"source":"deployed","digest":"sha256:…","receipt_id":"polrec_…","record_digest":"sha256:…","signed_by":"ed25519:…","applied_at":"…","path":"/etc/telos/deployed-policy","vocabulary":"documentation"}}
```

R-X lines carry `event`, `loop` and `rounds` as they always have. A read-floor line names the floor as the rule
(`secrets-floor`, `session-io-floor`, `memory-floor`) and the class (`secret-path`, `env-dump`, ...). A bootstrap
refusal carries `{"source":"bootstrap","digest":null,"receipt_id":null,"looked":[...]}`; a closed one
`{"source":"closed","path":…,"reason":…,"detail":…}`. No line carries a message, a path or a brief: the sweep
that counts refusals per 100 tool calls (T10) needs the rule, the class and the policy. An allow writes nothing.

## Who writes the directory

* **Until T6 and T7 land: the test-harness deployer**, `telos-hook policy deploy --from <repo> --to <dir>`. It
  copies a repository's `.caretaker/policy/` (what `caretakerctl policy sign` and `policy apply` wrote) into the
  deployment directory and takes the latest applied receipt as the pointer. **It writes no keys** (there is no
  `--keys-dir`): it reads what it wrote the way the hook does - ownership, keys beside the artefact, pointer,
  anchor, verification - and reports the hook's own reason (`REFUSED … <reason>`), exit 2, with the pointer left in
  place so the hook names the cause too; a deployment it cannot verify is never reported as deployed on its own
  word. Run as a user, it is refused on the directory's ownership; as root with the anchor in place, it is read
  back as deployed. The proof in `telos-hook/tests/policy_reader.rs` runs it as root after every apply.
* **T6 (meshd)** writes the same directory from the published bundle: the stream, the two copies and the receipts
  as the bundle carries them, `current` from the bundle's receipt - as root, into a root-owned directory. It
  writes no keys; the key registry reaches the host as the anchor, by the owner's hand (T7's unit, until the
  registry's own deployment lands). It needs nothing from telos-hook beyond this page: the directory layout, the
  pointer's schema, the ownership rules, and the rule that an explicit path that is empty is closed.
* **T7 (the Galvanize unit)** installs the hook binary beside it and runs the reader's own check
  (`telos-hook policy status`) as the unit's `assert`: a host whose deployment reads closed fails the unit's verify
  phase, naming the reason. The unit's `PreTask` refusal on a live session is T7's own.
* **T8 (the saga)** sequences build → gates → publish → deploy → verify; the verify phase is `policy status`.

What T4 needs from T6/T7, exactly: this directory, written whole and root-owned (0755, files 0644), with
`current` naming an applied record the stream holds, and no `keys/` inside it; and the anchor
`/etc/telos-policy/keys` (root, 0755; keys 0644, plain files) holding the owner's trusted keys. Nothing else;
nothing here is stubbed.

## The proof (the test harness)

`telos-hook/tests/policy_reader.rs`, through the real binary, a fresh process per call:

* a repository carrying caretaker's committed documentation artefact byte for byte
  (`tests/fixtures/harness-policy.toml`, digest `sha256:5f56de9f…`, caretaker `1dadbf67`), a stable signing key,
  pull requests merged with merge commits, and the stand-in review the T3 tests use (a forge answering for the
  fixture's HEAD: merged, its head the artefact's blob, approved by `reviewer-one`, a login other than the
  author's) - the test-harness form, until the owner decides who approves a policy pull request;
* `caretaker_harness_policy::sign` and `apply` - the calls `caretakerctl policy sign | apply` make - write the
  stream, the copies and the receipts; `policy_reader::deploy` writes the deployment; the hook reads it;
* **the before/after**: `zai/glm-5.4` allowed; a pull request moves it to `banned`; sign, apply (a receipt),
  deploy; the SAME binary refuses it, with `[owner-floor R-M] the model … is banned by the owner (the deployed
  policy <digest>)` and `[policy in force: the deployed artefact <digest> (receipt <polrec_…>…]`, and the record
  carries the digest and the receipt id. Nothing rebuilt, nothing installed: zero hand steps;
* **the negative control**: one byte flipped in `applied/<digest>.toml` (the `1` of `max_rounds = 1`) - every
  judged call is refused with `(tampered-artefact): … first difference at byte 13 (signed 0x31, found 0x32); it
  now hashes to <digest>`; a pure read is allowed; the byte put back, the same binary reads the policy again;
* unsigned (the signature blanked: `chain-broken`, `UNSIGNED`), no keys (`no-trusted-keys`), no pointer, a pointer
  to another record, an explicit path to nowhere, a deployer handed the wrong key (no pointer left);
* the tables read from the artefact, not the binary: a phrase the binary does not know, a destructive class it
  does not have, and the deployed map's bridges - each refused under the deployed policy and allowed under the
  bootstrap tables;
* **the rule texts are delivered** (review G2): `harness generate` and `harness render` read the policy at start
  and the MCP server reads it at every call, so a reworded R-B in the artefact is in the rendered harness without
  a rebuild - and a running `harness-mcp` writes the old wording again at its next `harness_generate` after a
  rollback is deployed under it (the same process, before and after);
* **the anchor** (review G3): an artefact the agent signed and deployed with the hook's own deployer, run as a
  user with its own `keys/` copied in, is refused by name and kimi's ban and R-C's strict mode hold; the SAME
  artefact is accepted once the owner places the agent's key in the root anchor and deploys as root; an anchor
  with a user-owned key, a group-writable directory or key, or a symlinked key is refused by name and nothing is
  installed; a pointer edited back to an earlier record is `pointer-stale`. The mutation control: a reader that
  admits deployment-dir keys again turns two of these tests red;
* these rows are ownership facts, so the tests that deploy run AS ROOT - in a root container on the build box
  (`.item-637/run-policy-root.sh`; sudo is never an agent's to use) - and say so and pass vacuously without root;
  the bootstrap-only rows run anywhere.
* the Pi path's ordering (the read floor first) and its destructive half (judged on the command position: `sudo`
  refused, `grep -rn sudo docs/` and a file read of a path carrying a power command's name allowed).

## The Pi path's post-tool seam

`telos-hook post-tool` redacts every tool result it is handed (PRs 29, 30, 33, 34). On Pi the only way a tool
result reaches it is an extension's `tool_result` handler, and the installed `peregrine-governance` adapter has
none; nothing inside `telos-hook` can see a Pi tool result. The handler is specified as a reference extension,
`telos-hook/tests/fixtures/pi-profile/extensions/telos-post-tool-seam/index.ts`, and proven on a scratch profile
(`telos-hook/tests/pi_redaction_path.rs`: a fake model on loopback asks for one `bash` call whose OUTPUT carries a
synthetic token; the session file and the next request the model receives hold 0 occurrences and the `[REDACTED]`
marker; without the handler both hold the token - the mutation control). **The handler fails closed** (review G1):
the spawn, the exit status, the stdout read, the parse and the shape are all inside one path, and any of {hook
absent, non-zero exit, empty answer, non-JSON, JSON without the redaction fields, timeout, abort} replaces the
result with the marker and writes one record naming the cause (`hook-absent`, `hook-exit-N`, `hook-empty`,
`hook-non-json`, `hook-no-fields`, `hook-timeout`, `hook-aborted`). The cause is classified from what the hook DID
- its exit status and its stdout - never from the error of our own stdin write: a hook that exits before reading
the payload (the installed 2026-12-13 `telos-hook`, which has no post-tool phase) is `hook-empty`, not
`hook-failed`. That installed binary is the fixture for the fail-closed rows (`TELOS_HOOK_OLD` naming a copy);
each failure mode is a test, and with the handler as it was before the fix two of them are red. The handler is filed where the adapter's
source now lives: [webfold-ai/peregrine-harness#114](https://github.com/webfold-ai/peregrine-harness/pull/114), which
restores `extensions/peregrine-governance/` (a verbatim copy of the installed adapter, except four private-shape
defaults a public tree cannot carry) with the handler beside `tool_call`; the reference extension here is the test
fixture, and names that source as the deployed form ([`OUTPUT-REDACTION.md`](../OUTPUT-REDACTION.md)'s Pi row).

## Doc gates for this page

`python3 -m unittest tools/owner-floors/test_owner_floors_doc.py` and `python3 tools/owner-floors/exposure_scan.py`
(0 hits on the diff; main's 24 pre-existing hits unchanged). The page names no address, bridge, VLAN, id or host
outside the documentation vocabulary.
