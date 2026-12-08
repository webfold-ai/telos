# The owner floors

The owner's standing rules, compiled into the machine floor. They live in
`telos-harness/src/owner_floor.rs` (`RULES`, `check`, `check_payload`) and run at every tool call through:

* `telos-hook gate` — the Claude Code `PreToolUse` hook (and the Codex/Antigravity hook scripts that call it),
* `telos-hook harness check --runtime pi --tool T --input JSON` — the Pi seam (`{"decision":"deny","reason":…}`, exit 2),
* `telos_harness::owner_floor::check` / `check_payload` — in process, for any other caller.

A refusal exits 2 and its message starts with the tag `[owner-floor <id>]`, so an exit 2 is always attributable to one
rule. A mechanical rule is rank 0 and cannot be waived by a harness, a task key or `TELOS_HARNESS_GATE=off`; an
advisory rule is rank 1 and is delivered as text only.

The full rule set is the `RULES` table in the source (R-A reporting, R-B no idle, R-C workstation, R-D decide, R-E
CT/VM limits, R-F no memory stores, **R-P placement**, **R-M model pool**); each rule's own text is what an agent
reads. R-C's spellings are listed in `telos-harness/tests/r_c_table.tsv`; this file documents the two floors added
with the owner floors work.

## R-P — the placement floor

**Tag** `[owner-floor R-P]` · **rank** 0 · **always on** (not a workstation rule: the segment a guest lands on is the
owner's decision wherever the command is typed).

### What it refuses

1. **A guest placement onto a forbidden segment.** Any command carrying a `--net<N>` operand
   (`pct set|create|restore|clone|move`, `qm set|create|clone`, `pvesh create …/lxc|qemu`, or a bare `--net<N>`) is
   refused when the operand names `bridge=vmbr0`, `bridge=twnprod`, any bridge carrying VLAN 63 (`vlan63`, `vmbr63`,
   `vmbr0.63`, `br63`, `tag=63`), or an `ip=`/`gw=` inside **10.0.63.0/24** or **10.0.103.0/24**, and the target is a
   Webfold guest (hostname `wf-*`, `webfold-*`, `openlane-*`, `lorelake-*`, or containing `freighter`, `nexus`,
   `agents-api`).
2. **A placement that names no hostname**, because the floor cannot tell whether it is a Webfold guest. This is
   REFUSED BY DEFAULT; it is allowed only when the line carries the explicit marker
   `--webfold-segment=staging|production` **and** every bridge and address on the line is inside that segment
   (staging = the VLAN 746 bridges and 10.7.46.0/24, production = the VLAN 747 bridges and 10.7.47.0/24). The marker
   never buys a forbidden segment, and never buys a segment it does not name.
3. **A write into a deployment tree whose new text carries a forbidden literal.** The deployment tree is any path
   with a `deploy/` segment (`deploy/**`, `*.yml`, `*.yaml`, `*.vars`, `*.env`, `*.env.*`, `*.toml` and the README
   files under `deploy/`). The forbidden literals are an address in 10.0.63.0/24 or 10.0.103.0/24, and a bridge
   assignment naming vmbr0, twnprod or a VLAN 63 bridge — `bridge=vmbr0`, `bridge=twnprod`, `bridge: vmbr0` (the YAML
   form is the same assignment) and the bare `vlan63`. This is judged on the write/edit tool payload and on the shell
   forms `sed -i`, `tee` (including a producer piped into it, `echo 'bridge=vmbr0' | tee file`), `cat >`, `printf >`,
   `echo >>`, `cp` onto, `mv` onto, `dd of=` (reading what its `if=` names), `git apply` and `patch`. A `sed`/`perl`
   substitution is judged on its replacement, and a BARE forbidden bridge name there (`s/vmbr746/vmbr0/`) counts as
   the assignment it stands for.

The floor judges the LOCAL command line whatever the remote end is: `ssh host 'pct set …'` is read as written.

### What it allows

**A forbidden literal in a MESSAGE or a COMMENT is not a placement and is never refused**: a commit message, a
`gh pr comment` / `gh issue comment` body, an `orca bot item comment --text`, a report body, and any line of a written
file that IS a comment (`#`, `//`, `;`, `<!--`) are prose. The floor still refuses a real placement in the same
command, and a non-comment line in the same file.

Reads (`pct config|list|status`, `qm config|list`, `ssh host ip addr`, pings, `grep`/`cat`/`jq` over a deploy file),
the router's own 10.0.63.1 as the target of a read, addresses in 10.7.46.0/24 and 10.7.47.0/24, non-Webfold guests
(an explicit non-Webfold hostname, CT 117 peregrine1, CT 592 concierge), and a substitution that REMOVES a forbidden
address (`sed -i 's/10.0.63.5/10.7.46.26/'` is judged on its replacement, so remediation is never blocked).

### The message

```
[owner-floor R-P] this command places a guest on a forbidden segment (bridge=vmbr0). place Webfold guests on
VLAN 746 (staging) or 747 (production); 10.0.63.0/24 and the hypervisor management network 10.0.103.0/24 are forbidden.
```

### The exception: `.telos/placement-allow`

A repository may carry `.telos/placement-allow` so that a README can say an address is forbidden. One entry per line:

```
deploy/README.md                 # the whole file may mention a forbidden address
10.0.63.0/24 is forbidden        # only this line may mention it
```

An entry is a **path** (a glob: `*` does not cross `/`, `**` does) or a **line matcher** (the same glob applied to a
line of the new text) — the hook is std-only, so a matcher is a glob and not a regular expression. Every entry is
tried both ways: an entry that matches the path covers the whole file, and otherwise every line carrying a forbidden
literal must be covered by some entry. ` # reason` after the matcher is free text.

The file is read from its **COMMITTED version only** (`git show HEAD:.telos/placement-allow`): an entry that exists
only in the working tree grants nothing, because an allow-list an agent can widen in place is a switch, not an
exception. A write to it (the write/edit payload, or any shell write form) is refused unless **every line of the new
content is already a line of the committed version** — deleting lines is allowed, adding or editing one is refused
with a message that prints the committed baseline. If git is unavailable, the file is untracked, or the comparison
cannot be made for any other reason, the write is refused (fail closed). Widen it the way code changes: a commit, a
review, a rebuild from main. Shell writes are refused outright as well, because the new text of a shell write cannot
be read exactly.

### Known limits (stated, not hidden)

* A file written by an interpreter (`python -c`, `node -e`), an operand built by `$(...)` or a variable, and a bridge
  named in a way this classifier cannot read are not covered.
* A `sed`/`perl` substitution is judged on its REPLACEMENT only: a redirect of a file whose forbidden address the
  substitution does not match is not caught.
* The producer piped into `tee`, a `dd if=` operand and a bare bridge name in a substitution replacement ARE covered
  now (they were the review's named evasions); the remaining boundary is the one above, a classifier and not a shell.
* In the live gate the secrets floor refuses an environment file (`.env`, `.env.*`) BEFORE R-P runs, so a
  deployment-tree `.env` write is refused with the `[secrets-floor]` tag rather than `[owner-floor R-P]`. Both are
  rank 0; the table does not carry `.env` rows for that reason.
* `telos-harness/tests/r_p_table.tsv` lists every spelling that IS covered.

## R-M — the model-pool floor

**Tag** `[owner-floor R-M]` · **rank** 0 · **always on**.

### What it refuses

Exactly two shapes:

1. **A command line that launches or configures an agent with a model operand**: `--model <id>` (or `--model=<id>`)
   on ANY command, `--agent <id>` when the id has the shape `provider/model`, and `-m <id>` / `-m<id>` on a segment
   that launches a known agent runtime. The launcher list is `MODEL_LAUNCHERS` in the source: `pi`, `claude`,
   `claude-agent-teams`, `codex`, `opencode`, `orca`, `orca-ide`, `codebuddy`, `antigravity`, `goose`, `droid`.
   `-m` inside a runner (`ssh host 'pi -m x'`, `bash -c "pi -m x"`) is read as the agent's, and a path that merely
   contains a launcher name (`git commit -m 'kimi/k2' -- src/api/pi`) is not a launch. A new runtime launched with
   `-m` is outside the floor until it is added to that list; `--model` needs no entry.
2. **A WRITE of a `model = "…"` / `model: "…"` / `"model": "…"` configuration line** into a file: the write/edit
   payload, or the new text of a shell write (`echo 'model = "kimi/k2"' > config.toml`, `sed -i`, `cp` onto).

Everything else PASSES: `cat`, `grep`, `rg`, `git log`/`show`/`blame`, `git log -S`, `echo`, `printf` to stdout, `sed`
without `-i`, a read of the policy file, and a commit message or a comment that quotes a model. A read whose TEXT
happens to carry a `model = "…"` assignment is not a model operand and is never refused.

* `kimi-coding/*`, `kimi/*`, `moonshotai/*` — **banned absolutely** by the owner; no override exists, not even in the
  policy file.
* A model whose policy entry is `state = "exhausted"` while its `until` (or `reset = "daily"`) is in the future.
* **A model with no entry at all.** An unlisted model is refused: a floor that allows whatever is new is not a floor.
  The refusal names the model and prints the one line to add.

Bare `pi` with no model is allowed: the session's configured model governs.

### The policy file: `telos-harness/policy/pools.toml`

```toml
version = 3

[[pool]]
name = "anthropic"
state = "exhausted"
until = "2026-12-11T13:00:00Z"

# opencode-go has NO [[pool]] entry: the free route answers while the paid plan is exhausted
[[model]]
id = "opencode-go/subq-savant-1.4"
state = "exhausted"
until = "2026-12-26T00:00:00Z"

[[model]]
id = "opencode-go/subq-savant-1.4-free"
state = "allowed"
lanes = 2
reason = "free route inside the opencode-go provider; …"
```

R-M is **model-granular**: an entry refuses the model it names, and a provider's exhaustion does not refuse that
provider's other models. A `[[pool]]` entry therefore exists only for a provider with no model of its own to allow or
to time separately (`openai-codex`, `anthropic`, and the three banned providers). Resolution order: the hard-coded
bans, then the model's own entry, then its provider's entry, then refused. The file is compiled into the hook
(`include_str!`), so **it is the only way to change a model's state, and it changes the way code changes**: a commit,
a review, a rebuild from main. There is no environment variable and no flag — an override an agent can set is not a
floor.

Today's states (2026-12-08): `openai-codex/*` exhausted until the owner's reset (the policy sets no date), `anthropic/*`
until 2026-12-11T13:00:00Z, the named opencode-go paid models until 2026-12-26T00:00:00Z; allowed `minimax/MiniMax-M4`,
`minimax/MiniMax-M3`, `zai/glm-5.4`, `zai/glm-5.3`, `zai/glm-5.3-flash` and **one** opencode-go route,
`opencode-go/subq-savant-1.4-free` (lanes = 2).

**What the unlisted rule refuses, named rather than hidden.** The owner named one route, so these are refused today
and the refusal prints the line that would allow each:

* `opencode/subq-savant-1.4-free` — the same free route under the opencode CLI's provider id. It is not an allowance
  the owner granted; if a lane needs that spelling, add the `[[model]]` line the refusal prints.
* any opencode-go paid model the policy does not name (the paid plan's reset does not reach them: they are unlisted,
  not exhausted), and any other openrouter/`:free` route: a per-day quota (`reset = "daily"`, 50 requests/day, reason
  on the line). No free-route id is listed, so today they are refused by the unlisted rule — never silently allowed.

### The message

```
[owner-floor R-M] the model `anthropic/claude-sonnet-5-5` is exhausted until 2026-12-11T13:00:00Z
(telos-harness/policy/pools.toml: [[pool]] name = "anthropic" state = "exhausted" until = "2026-12-11T13:00:00Z";
the provider's plan is exhausted until the reset). use a pool listed allowed in the pools policy
(telos-harness/policy/pools.toml).
```

Every refusal names the MODEL and the policy line that decided it; an unlisted model gets the line to add:

```
[owner-floor R-M] the model `some/unlisted-model` is not listed in telos-harness/policy/pools.toml, and an unlisted
model is refused. To allow it, add this line to the policy (and rebuild the hook from main):
[[model]]
id = "some/unlisted-model"
state = "allowed"
```

### Time and the table

The exhausted models are the only time-dependent part of R-M, so their rows carry an explicit clock
(`telos-harness/tests/r_m_exhausted.tsv`, checked in process with `check_at`). Through the binary the expectation is
derived from the policy at the REAL clock, so the table stays true after 2026-12-11 without anyone editing it.

## The tables and the controls

| table | rows | refused | allowed |
|---|---|---|---|
| `telos-harness/tests/r_p_table.tsv` | 345 | 246 | 99 |
| `telos-harness/tests/r_m_table.tsv` | 231 | 146 | 85 |
| `telos-harness/tests/r_m_exhausted.tsv` (pinned clock) | 68 | 46 | 22 |

Each table is run twice: in process (`telos-harness/tests/r_{p,m}_table.rs`) and through the REAL `telos-hook`
binary (`telos-hook/tests/r_{p,m}_table.rs`) — `gate` on stdin, the pi seam, and the in-process check, with a
divergence test that fails if the three ever disagree, and a tag test that fails if a refusal does not name its rule.

`TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs a table against another build (used to prove the table is red on
main); `RP_REPORT=1` / `RM_REPORT=1` print one line per row.
