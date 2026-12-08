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
   forms `sed -i`, `tee`, `cat >`, `printf >`, `echo >>`, `cp` onto, `mv` onto, `dd of=`, `git apply` and `patch`.

The floor judges the LOCAL command line whatever the remote end is: `ssh host 'pct set …'` is read as written.

### What it allows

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

The file is **shrink-only**: a write that adds an entry is refused unless the file does not grow (an entry may be
removed, or replaced by a shorter one). Shell writes to it are refused outright, because the new text of a shell
write cannot be read exactly; it may only be shrunk through the write/edit tool.

### Known limits (stated, not hidden)

* A file written by an interpreter (`python -c`, `node -e`), an operand built by `$(...)` or a variable, and a bridge
  named in a way this classifier cannot read are not covered.
* A `sed`/`perl` substitution is judged on its REPLACEMENT only: a redirect of a file whose forbidden address the
  substitution does not match is not caught.
* In the live gate the secrets floor refuses an environment file (`.env`, `.env.*`) BEFORE R-P runs, so a
  deployment-tree `.env` write is refused with the `[secrets-floor]` tag rather than `[owner-floor R-P]`. Both are
  rank 0; the table does not carry `.env` rows for that reason.
* `telos-harness/tests/r_p_table.tsv` lists every spelling that IS covered.

## R-M — the model-pool floor

**Tag** `[owner-floor R-M]` · **rank** 0 · **always on**.

### What it refuses

Any command that starts or configures an agent worker on a forbidden pool: a `--model`, `-m` or `--agent` operand, or
a `model = "…"` / `model: "…"` / `"model": "…"` configuration line, naming

* `kimi-coding/*`, `kimi/*`, `moonshotai/*` — **banned absolutely** by the owner; no override exists, not even in the
  policy file;
* a pool the policy marks `state = "exhausted"` while its `until` is in the future.

Bare `pi` with no model is allowed: the session's configured model governs.

### The policy file: `telos-harness/policy/pools.toml`

```toml
version = 1

[[pool]]
name = "openai-codex"
state = "exhausted"
until = "2026-12-11T13:00:00Z"

[[model]]
id = "minimax/MiniMax-M4"
state = "allowed"
```

The file is compiled into the hook (`include_str!`), so **it is the only way to change a pool's state, and it changes
the way code changes**: a commit, a review, a rebuild from main. There is no environment variable and no flag,
because an override an agent can set is not a floor. Resolution for `<provider>/<model>`: the hard-coded bans first;
then an exact `[[model]]` with `state = "allowed"`; then a `[[pool]]` with `state = "exhausted"`, refused while
`until` is in the future and allowed once it has passed (an absent `until` means forever); anything not named is
allowed.

Today's states: `openai-codex` and `anthropic` exhausted until 2026-12-11T13:00:00Z, `opencode-go` until
2026-12-26T00:00:00Z, `kimi-coding`/`kimi`/`moonshotai` banned; allowed `minimax/MiniMax-M4`, `minimax/MiniMax-M3`,
`zai/glm-5.4`, `zai/glm-5.3`, `zai/glm-5.3-flash`.

### The message

```
[owner-floor R-M] the model pool `anthropic` is exhausted until 2026-12-11T13:00:00Z (pools policy): `anthropic/claude-sonnet-5-5`
is refused until then. use a pool listed allowed in the pools policy (telos-harness/policy/pools.toml).
```

### Time and the table

The exhausted pools are the only time-dependent part of R-M, so their rows carry an explicit clock
(`telos-harness/tests/r_m_exhausted.tsv`, checked in process with `check_at`). Through the binary the expectation is
derived from the policy at the REAL clock, so the table stays true after 2026-12-11 without anyone editing it.

## The tables and the controls

| table | rows | refused | allowed |
|---|---|---|---|
| `telos-harness/tests/r_p_table.tsv` | 288 | 220 | 68 |
| `telos-harness/tests/r_m_table.tsv` | 192 | 129 | 63 |
| `telos-harness/tests/r_m_exhausted.tsv` (pinned clock) | 60 | 30 | 30 |

Each table is run twice: in process (`telos-harness/tests/r_{p,m}_table.rs`) and through the REAL `telos-hook`
binary (`telos-hook/tests/r_{p,m}_table.rs`) — `gate` on stdin, the pi seam, and the in-process check, with a
divergence test that fails if the three ever disagree, and a tag test that fails if a refusal does not name its rule.

`TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs a table against another build (used to prove the table is red on
main); `RP_REPORT=1` / `RM_REPORT=1` print one line per row.
