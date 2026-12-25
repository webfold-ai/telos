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
CT/VM limits, R-F no memory stores, **R-P placement**, **R-M model pool**, **R-X bounded experiment loops**, **R-W lane waiting**, **R-I immutable scaffold**, **R-T plain-text rich text**); each rule's own text is what an agent
reads. R-C's spellings are listed in `telos-harness/tests/r_c_table.tsv`; this file documents the floors added
with the owner floors work.

The floors as data (every rule, where it lives, its recorded false positives, a KEEP / MOVE / RETIRE verdict) and the
deployed target architecture are [`harness-policy/floors-as-data.md`](harness-policy/floors-as-data.md) and
[`harness-policy/target-architecture.md`](harness-policy/target-architecture.md) (Operately project Harness policy by
deployment, milestone M0).

## R-C — remote builds (Orca item 495)

**Tag** `[owner-floor R-C]`. R-C still applies only on a recognised workstation (item 220, unchanged); what the
remote-build policy changes is what it does with a local BUILD.

Every R-C refusal for `cargo`, `rustc`, `nix`, `docker` and a JS runner prints the one sanctioned remote command and
the route:

```
cargo remote -- <cargo command> [cargo args...]
route: cargo-remote -> lore-submit -> lore-runner on the remote runner (microvm executor), config ~/.config/cargo-remote/cargo-remote.yaml;
       a JavaScript runner: ssh to another host and run it there;
       ssh: SSH_AUTH_SOCK=<agent-socket> UserKnownHostsFile=<fleet-pinned-known-hosts> StrictHostKeyChecking=yes
```

The two ssh values are placeholders in this public tree: the real ones are looked up at run time from
`TELOS_REMOTE_SSH_AUTH_SOCK` and `TELOS_REMOTE_KNOWN_HOSTS` (the owner's Home config or the policy environment sets
them). No internal path, host or login is compiled in.

The allow-list is `cargo remote`, `cargo-remote`, `lore-submit`, `lore-runner`, `ssh` with the pinned known_hosts, and
`box-run`/`pct exec`. It is never a local build.

### Strict (the item 220 default) and advisory (an explicit owner policy)

* **Strict** prints the route and REFUSES. This is the item 220 default on a recognised owner workstation when NO
  owner policy is placed. It is also what an ignored or malformed policy falls closed to.
* **Advisory** prints the route and ALLOWS the local build. It can be selected ONLY by a root-owned, non-symlink,
  not group- or world-writable file at `/etc/telos/remote-build-policy.json`: the agent runs as the owner user, so a
  user-owned path could otherwise weaken the floor. A policy in XDG (or any user-owned path) and the environment
  override can only STRENGTHEN (select strict), never weaken. A plain install with no policy is strict. Where the
  workstation is not recognised R-C is inert (no check, no advisory).

The policy is read at hook start: `TELOS_REMOTE_BUILD_POLICY_JSON` (the JSON text, strict only) is tried first, then
`$XDG_CONFIG_HOME/telos/remote-build-policy.json` (or `$HOME/.config/telos/remote-build-policy.json`), then
`/etc/telos/remote-build-policy.json`. The same resolution as R-P's placement policy. `owner` and `mode` are checked
when the file is read. A policy file that is a SYMLINK, not owned by root or the running user, or group- or
world-writable, is IGNORED with a printed reason and the policy stays STRICT (fail closed to the stricter mode, never
to allow). Bad JSON is strict for the same reason. An agent or a hook never writes the live file: a Write, or a shell
write naming it with any tool (python, perl, install, tee, cp, mv, sed -i, dd), is refused; a plain read stays allowed.

The candidate is `telos-harness/policy/remote-build-policy.json` (`owner: Hubert`, `mode: strict`). The owner or Home
installs it (never the agent):

```sh
install -D -m 0644 telos-harness/policy/remote-build-policy.json "$HOME/.config/telos/remote-build-policy.json"
```

A policy that selects ADVISORY must be placed by root at the system path; a user path cannot do it.

### ssh/scp/rsync are not gated by destination

The floor exists to stop BUILDS running on the workstation, and an ssh to another host never builds here. So `ssh`,
`scp` and `rsync` are NOT restricted to hosts the policy names: any destination other than this machine is allowed,
including one that runs a build at the far end (that is the sanctioned route). `remote_builders` in the policy is a
ROUTING HINT only - it may be named in a refusal or in the `cargo remote` route - and an empty or absent policy does
not block ssh.

What stays refused is a connection to THIS machine: `localhost` and `*.localhost`, any loopback address (`127.0.0.0/8`,
`::1`), this machine's own hostname, and any of its interface addresses (read from the hostname resolution and from
procfs). Every spelling is read: `user@host`, a `-J` jump host, `-o Hostname=`, `-o ProxyJump=`, `-o ProxyCommand=`,
and the `host:path` of scp/rsync. So `ssh localhost cargo build` cannot turn the sanctioned route into a local build,
while `ssh some-other-host cargo build` is allowed.

### Child launches

A launcher call that assigns, exports or unsets `TELOS_REMOTE_BUILD_POLICY_JSON`, `XDG_CONFIG_HOME`, `HOME`,
`TELOS_WORKSTATION*`, `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE` or `SSH_*` for a build or an agent runtime is refused: an
agent could give itself a different policy or a different workstation recognition. `env -i` and `env -u` are read too.

### Recorded open routes (non-gating)

These are known gaps, recorded rather than hidden: a command launched through `xargs`, and one launched by
`find -exec`, is not followed into the launched command; a command built by `$(...)` or a variable, and a binary
renamed or run through an interpreter other than sh/bash/zsh/dash/ksh/ash `-c` and `eval`, are not covered either.
The ssh target rule is a classifier, not a resolver: a host alias whose ssh config points at this machine is not
followed.

The wrapper handling follows the command a wrapper runs: `setsid`, `taskset`, `chrt`, `flock`, `script -c`,
`start-stop-daemon --exec`, `daemonize`, `systemd-run`, `unshare`, `nsenter`, `runuser`, `su -c`, `doas`, `chroot`,
`firejail`, `bwrap`, `proot`, `parallel`, `watch`, `at`, `batch` and `caffeinate` are covered (their own options are
skipped, including the value-carrying forms: `bwrap --bind|--dev-bind|--ro-bind SRC DEST`, `--unshare-*`, `--chdir`,
`--setenv` and `--`; `proot -b|-r|-w`; `firejail --private=...`; `chroot --userspec`; `unshare` and `nsenter` flags
with values). Not covered, and left open here: a wrapper whose command comes from a FILE or stdin rather than its argument
list (`at -f`, `batch` with a here-doc body read by the wrapper, a `parallel` template from a file), `expect`, and
`socat EXEC:`. A `find -exec` or `xargs` launch is the same class as above.

### The launcher check

A worker spec or launcher brief that asks for a build (`cargo build|test|check|clippy|run`, `rustc`, `nix build`,
`docker build`, `npm run build`, `bun test`, ...) and carries no remote route (`cargo remote`, `cargo-remote`,
`lore-submit`, `box-run`, `ssh`, `pct exec`) is refused, whether it is written into a brief-like file or passed inline
as `--spec`, `--brief`, `--prompt`, `--task` or `-p`.

### Rebuild and install

The hook is rebuilt from this branch on the remote builder; the owner or Home installs the binary. The agent does not touch
`~/.local/bin`. Since T4 this is for a change to the hook's CODE: a change to a floor's TABLE is a change to the signed
policy artefact in caretaker, deployed to the host and read by the same binary at its next start
([`harness-policy/deployed-policy.md`](harness-policy/deployed-policy.md)); no rebuild, no install per change.

## R-P — the placement floor

**Tag** `[owner-floor R-P]` · **rank** 0 · **always on** (not a workstation rule: the segment a guest lands on is the
owner's decision wherever the command is typed).

### The policy: documentation in public, private where the owner deploys it

R-P judges by a **policy**, never by source: `telos-harness/policy/placement.json` names the forbidden networks and
bridges, the forbidden VLAN, the segments the marker may name, the guest ids known not to be Webfold's, and the
hostname markers that make a guest a Webfold guest. **This repository carries only the DOCUMENTATION policy** (RFC
5737 documentation blocks and RFC 2544 benchmarking blocks, invented bridges, VLANs and names), so the public tree
names no real network, bridge, CT id or host — not in code, not in the docs, not in a test vector. Every address,
bridge, VLAN and hostname in this file and in `r_p_table.tsv` is that documentation map.

A hook resolves the policy it judges by at run time, in this order:

1. `TELOS_PLACEMENT_POLICY_JSON`, when it is set: the private policy's JSON text. It wins over everything else (a
   build given it compiles it in; a running hook also reads it from the environment).
2. `$XDG_CONFIG_HOME/telos/placement-policy.json` (`$HOME/.config/telos/placement-policy.json` when
   `XDG_CONFIG_HOME` is unset or empty).
3. `/etc/telos/placement-policy.json`.

The first path that holds a file is the policy in force; a later path is never tried once a file was found. With no
environment at all, a hook therefore reads the config file and then the system one. **Who deploys it:** the owner, or
SRE acting for the owner, by placing the private policy on the host from the private repository that holds it —
never a hook. An AGENT may perform the placement only when ALL three hold: (1) the policy's bytes come from the
private tree or a mechanical derivation of it (never typed by the agent, never altered), (2) the owner's written
instruction to place it is on record (an Orca item comment quoting the instruction, with its event id), and (3) the
placement is recorded as a receipt — path, size, mode, sha256, the instruction it rests on — on that item in the
same turn. An agent that places a policy without all three has granted itself a floor: rank 0. The committed IaC
under `peregrine-sre` `infra/proxmox` is the PROPOSAL for that deployment; nothing in this repository creates it.

**PLACE THE PRIVATE POLICY BEFORE INSTALLING A HOOK BUILT FROM THIS MAIN.**

What a hook does when its policy cannot judge:

* **No policy at any host path, or a policy that is present but does not parse** (or cannot be read): every placement
  and every deployment-tree write is REFUSED (fail closed), and the refusal names the paths it looked in. A read is
  never R-P's to judge.
* **The documentation policy on a recognised workstation** (the owner's desktop, by R-C's own recognition), whether
  it was compiled in or read from a host file: the same — closed, not silently inert on the cluster the hook was
  installed for. A hook rebuilt from the public source and installed on the workstation refuses every placement
  until the private policy is placed at one of the paths above.
* **The documentation policy anywhere else** (CI, the remote builder, a contributor's machine): it judges the
  documentation vectors, which is what the table is made of; it is inert on real networks, which is the point of it.

### What it refuses

1. **A guest placement onto a forbidden segment.** Any command carrying a `--net<N>` operand
   (`pct set|create|restore|clone|move`, `qm set|create|clone`, `pvesh create …/lxc|qemu`, or a bare `--net<N>`) is
   refused when the operand names `bridge=vmbr9`, `bridge=testwan`, any bridge carrying VLAN 58 (`vlan58`, `vmbr58`,
   `vmbr9.58`, `br58`, `tag=58`), or an `ip=`/`gw=` inside **192.0.2.0/24** or **198.18.0.0/24**, and the target is a
   Webfold guest (hostname `doc-*`, `example-*`, `sample-*`, `demo-*`, or containing `alphaone`, `betatwo`,
   `gamma-svc`).
2. **A placement that names no hostname**, because the floor cannot tell whether it is a Webfold guest. This is
   REFUSED BY DEFAULT; it is allowed only when the line carries the explicit marker
   `--webfold-segment=staging|production` **and** every bridge and address on the line is inside that segment
   (staging = the VLAN 362 bridges and 198.51.100.0/24, production = the VLAN 364 bridges and 203.0.113.0/24). The marker
   never buys a forbidden segment, and never buys a segment it does not name.
3. **A write into a deployment tree whose new text carries a forbidden literal.** The deployment tree is any path
   with a `deploy/` segment (`deploy/**`, `*.yml`, `*.yaml`, `*.vars`, `*.env`, `*.env.*`, `*.toml` and the README
   files under `deploy/`). The forbidden literals are an address in 192.0.2.0/24 or 198.18.0.0/24, and a bridge
   assignment naming vmbr9, testwan or a VLAN 58 bridge — `bridge=vmbr9`, `bridge=testwan`, `bridge: vmbr9` (the YAML
   form is the same assignment) and the bare `vlan58`. This is judged on the write/edit tool payload and on the shell
   forms `sed -i`, `tee` (including a producer piped into it, `echo 'bridge=vmbr9' | tee file`), `cat >`, `printf >`,
   `echo >>`, `cp` onto, `mv` onto, `dd of=` (reading what its `if=` names), `git apply` and `patch`. A `sed`/`perl`
   substitution is judged on its replacement, and a BARE forbidden bridge name there (`s/vmbr362/vmbr9/`) counts as
   the assignment it stands for.

The floor judges the LOCAL command line whatever the remote end is: `ssh host 'pct set …'` is read as written.

### What it allows

**A forbidden literal in a MESSAGE or a COMMENT is not a placement and is never refused**: a commit message, a
`gh pr comment` / `gh issue comment` body, an `orca bot item comment --text`, a report body, and any line of a written
file that IS a comment (`#`, `//`, `;`, `<!--`) are prose. The floor still refuses a real placement in the same
command, and a non-comment line in the same file.

Reads (`pct config|list|status`, `qm config|list`, `ssh host ip addr`, pings, `grep`/`cat`/`jq` over a deploy file),
the router's own 192.0.2.1 as the target of a read, addresses in 198.51.100.0/24 and 203.0.113.0/24, non-Webfold guests
(an explicit non-Webfold hostname, CT 204 tenant-one, CT 431 tenant-two), and a substitution that REMOVES a forbidden
address (`sed -i 's/192.0.2.5/198.51.100.26/'` is judged on its replacement, so remediation is never blocked).

### The message

In the documentation policy's words here; the owner's build prints the private policy's:

```
[owner-floor R-P] this command places a guest on a forbidden segment (bridge=vmbr9). place Webfold guests on
VLAN 362 (staging) or 364 (production); 192.0.2.0/24 and the hypervisor management network 198.18.0.0/24 are forbidden.
```

### The exception: `.telos/placement-allow`

A repository may carry `.telos/placement-allow` so that a README can say an address is forbidden. One entry per line:

```
deploy/README.md                 # the whole file may mention a forbidden address
192.0.2.0/24 is forbidden        # only this line may mention it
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
* **A WRITE TARGET makes the floor read its file operands.** For a redirect, `tee`, `cp`/`mv`/`install` onto, `dd of=`
  or a patch, the command's file operands are read (at most 8 files, 64 KiB each) and their content is judged as the
  text being written. So a write that names a file carrying an unbounded loop phrase is refused under R-X, and one
  that names the floor's own sources or a model configuration is refused under R-M - even when the command is only a
  copy. This is fail-closed by design: do not redirect or copy a command that names such files.
* In the live gate the secrets floor refuses an environment file (`.env`, `.env.*`) BEFORE R-P runs, so a
  deployment-tree `.env` write is refused with the `[secrets-floor]` tag rather than `[owner-floor R-P]`. Both are
  rank 0; the table does not carry `.env` rows for that reason.
* Without a policy that can judge (see the policy section above) R-P is CLOSED: it refuses every placement and every
  deployment-tree write rather than guess.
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

Two kinds of operand are checkpoints, not pool ids, and are not judged:

* **The `--model` / `-m` / `--hf-repo` operand of a known serving binary** - `llama-server`, `llama-cli`,
  `llama-bench`, `vllm`, `sglang`, `python -m vllm`, `magnitude`, `strata` (`SERVING_BINARIES` in the source; adding
  one is a reviewed edit). These load weights; they never choose the model an AGENT runs on.
* **An operand that is an EXISTING ABSOLUTE file path, with no `--provider` on the segment** - a checkpoint such as
  `/models/x.gguf`. The filesystem is tested at check time: the path must exist and be a regular file. A nonexistent
  path, a directory, a relative spelling and a provider-pinned operand are all still judged as the pool id they
  compose to (`--provider kimi --model k2` is `kimi/k2`; `./zai/glm-5.4` is unlisted), so a file named like the operand
  cannot hide a pool.

The agent invocations (`pi`, the worker launches) keep the check exactly as described above.

* `kimi-coding/*`, `kimi/*`, `moonshotai/*` — **banned absolutely** by the owner; no override exists, not even in the
  policy file.
* A model whose policy entry is `state = "exhausted"` while its `until` (or `reset = "daily"`) is in the future.
* **A model with no entry at all.** An unlisted model is refused: a floor that allows whatever is new is not a floor.
  The refusal names the model and prints the one line to add.

Bare `pi` with no model is allowed: the session's configured model governs.

### The policy file: `telos-harness/policy/pools.toml`

```toml
version = 5

[[pool]]
name = "anthropic"
state = "exhausted"
until = "2026-12-11T13:00:00Z"

# opencode-go has NO [[pool]] entry: the successor the provider names is allowed while the paid plan is exhausted
[[model]]
id = "opencode-go/subq-savant-1.4"
state = "exhausted"
until = "2026-12-26T00:00:00Z"

[[model]]
id = "opencode-go/subq-savant-1.4-free"
state = "banned"
reason = "the provider retired this route: HTTP 410 ModelDeprecated, 2026-12-23, …"

[[model]]
id = "opencode-go/subq-savant-1.5"
state = "allowed"
lanes = 2
reason = "the successor the provider names; …"

[[model]]
id = "openrouter/subquadratic/subq-savant-1.5"
state = "allowed"
lanes = 2
reason = "the paid route that answers; the store's other subq-savant-1.5 answers Model not found; …"
```

R-M is **model-granular**: an entry refuses the model it names, and a provider's exhaustion does not refuse that
provider's other models. A `[[pool]]` entry therefore exists only for a provider with no model of its own to allow or
to time separately (`openai-codex`, `anthropic`, and the three banned providers). Resolution order: the absolute
bans, then the model's own entry, then its provider's entry, then refused. **Where the entries come from (T4):** the
deployed, signed policy artefact caretaker applies (`policy/harness-policy.toml`, `[model_pools]`; reviewed pull
request, `caretakerctl policy sign`, `policy apply` with a receipt, deployed to the host), read by the hook at every
start - so a change to a model's state is a reviewed, signed change and a deployment, never a rebuild, and every R-M
refusal names the deployed artefact's digest and the receipt. On a host with no deployment anywhere the compiled-in
copy (`telos-harness/policy/pools.toml`, `include_str!`) is the bootstrap table, and the refusal says so. There is
still no environment variable and no flag an agent could set - the artefact is verified by signature, the override
would not be.

Today's states (2026-12-24): `openai-codex/*` exhausted until the owner's reset (the policy sets no date), `anthropic/*`
until 2026-12-11T13:00:00Z, the named opencode-go paid models until 2026-12-26T00:00:00Z; allowed `minimax/MiniMax-M4`,
`minimax/MiniMax-M3`, `zai/glm-5.4`, `zai/glm-5.3`, `zai/glm-5.3-flash` and **two** subq-savant-1.5 routes -
`opencode-go/subq-savant-1.5` (lanes = 2), the successor the provider named when it retired the free route
`opencode-go/subq-savant-1.4-free` (banned: HTTP 410 ModelDeprecated, 2026-12-23) but which that provider answers
Model not found for, and `openrouter/subquadratic/subq-savant-1.5` (lanes = 2), the paid openrouter route that answers
and is the fleet's working route (Orca item 871).

The rule text an agent reads in its harness does NOT restate these states: `constraints()` appends them, derived from
the compiled policy (`pools_summary`), so the delivered text cannot promise a date the policy no longer carries
(incident 1, 2026-12-12: the rule still said `openai-codex` until 2026-12-11T13:00:00Z after the policy had dropped
that date). An exhausted entry with no `until` and no `reset` is a **policy hold**: the floor does not know the
provider's real quota, the hold never lapses by clock, and its refusal says so. Two more launch spellings are judged
since that incident: every entry of `--models a,b` on an agent launch, and `--provider P --model M` as `P/M` (the
requested provider stays pinned to the operand).

**What the unlisted rule refuses, named rather than hidden.** The owner names one route, so these are refused today
and the refusal prints the line that would allow each:

* `opencode/subq-savant-1.4-free` and `opencode/subq-savant-1.5` — the two free routes under the opencode CLI's
  provider id. They are not an allowance the owner granted; if a lane needs that spelling, add the `[[model]]` line
  the refusal prints.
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

## R-X — the bounded-experiment-loop floor

**Tag** `[owner-floor R-X]` · **rank** 0 · **always on**.

Source: ScientistTwo (arXiv:2609.19644), Listing 1, `stage(candidate, critic, refine, max_rounds)`: every stage is one
loop, the critic decides at every stage, and refinement is bounded by a REQUIRED `max_rounds`. Its cost is in
refinement and experimentation (about 2.5 days and $3,765 per problem), so the budget belongs to the loop, not to the
writing. This floor makes that shape a telos rule instead of a brief's good intention.

### What it refuses

1. **A brief that describes an iterate-until-good loop with no numeric bound.** The loop phrases are a closed list
   (`LOOP_PHRASES`): `until green`, `until it passes`, `until they pass`, `until tests pass`, `until the tests pass`,
   `until the suite passes`, `until the build passes`, `until the reviewer is satisfied`, `until reviewer is
   satisfied`, `until review passes`, `until the review passes`, `until clean`, `until approved`, `until accepted`,
   `re-run until`, `rerun until`, `retry until`, `repeat until`, `loop until`, `iterate until`, `keep going until`,
   `keep iterating until`, `keep re-running until`, `keep rerunning until`. `until` alone is prose and is never judged.
   A phrase is matched as whole words: `until clean` does not match `until cleanup`.
2. **A bound that is not numeric.** A bound is one of `max_rounds: N`, `max rounds`, `round limit`, `rounds: N`,
   `rounds left: N`, `rounds_left=N`, `at most N rounds`, `no more than N rounds`, `bounded by N rounds`, `up to N
   rounds`, `max N rounds`, `N rounds max`, `<= N rounds`. A bare count is NOT a bound: `8 commits / 7 round-trips` is a history, not
   a budget. The number must sit in the same clause as `rounds` (`max 2 attempts, rounds are unlimited` is not a
   bound), and a bound is withdrawn by an unbounded qualifier after it (`unlimited`, `no limit`, ...) or by another
   LOOP that starts after it (`max 3 rounds, then keep going until green`).
3. **Where it is judged.** The write/edit payload (any file: a brief is written as text; for Pi's `edit` tool that
   includes its `newText`), the new text of a shell
   write (`cat >`, `tee`, `printf >`, `echo >>`, `sed -i`, ...), and a brief passed inline on a launcher command line
   (`--spec`, `--brief`, `--prompt`, `--task`, and `-p` after `intent` or an agent runtime such as `pi`/`claude`).
4. **A malformed critic verdict.** The three-way verdict is a typed contract (`Verdict`): `MERGE-READY` is accept;
   `MERGE-AFTER-DISPOSITION` is refine and MUST carry an explicit remaining-rounds count; `REJECT` is discard and MUST
   carry a reason. A refine with no count is an unbounded loop; a refine with zero rounds left is an exhausted budget;
   anything else is malformed.

### The window (stated exactly)

A bound beside a loop is the line BEFORE it or the three lines after it, which is how a brief states a loop and its
budget together. A standalone line that starts with `max_rounds` (or `round limit`) is the lane's budget and bounds
every loop in the brief. A local bound does not reach a loop ten lines away; declare the bound beside each loop, or
one standalone `max_rounds` line at the top.

### The verdict budget

The budget counts DOWN across re-reviews of the same PR: `rounds_used = rounds_total - rounds_left`. At zero the PR is
CLOSED with its trace kept and never re-opened for another round without a new item. `Verdict::audit` and the parse
error both carry the `rounds_exhausted` audit event, and `telos-hook harness verdict --text "<verdict>" --rounds <n>`
is the command that parses one verdict and writes that audit line, so an exhausted budget is recorded even by a caller
that does not go through the gate.

### The message

```
[owner-floor R-X] the brief describes an iterate-until-good loop ("until green", line 3) with no numeric max_rounds
bound. declare a numeric max_rounds for the loop (for example `max_rounds: 6`) so the experiment loop is bounded and
critic-gated by construction
```

### The audit receipt

Every refusal, every floor, produces one JSONL line (T4 widened the R-X record to every refusal), appended by the hook
to the harness's own state root: `$TELOS_HARNESS_DIR/audit.jsonl` when the harness is configured with one, else
`<home of the uid the kernel reports>/.local/state/telos/harness/audit.jsonl` (the home from the root-owned
`/etc/passwd`). `$HOME`, `$XDG_STATE_HOME` and `$TELOS_AUDIT_PATH` never select it. An R-X refusal (and an exhausted
budget) carries its structured fields as before:

```json
{"ts":1766000000,"rule":"R-X","tag":"[owner-floor R-X]","class":null,"event":"unbounded_loop_refused","loop":"until green","dispatch":"unknown","task":"item-308","item":"item-308","lane":"unknown","host":"<host>","rounds":null,"tool":"write","policy":{"source":"deployed","digest":"sha256:…","receipt_id":"polrec_…"}}
```

It carries the loop phrase, the provenance and the rounds, never the brief's text, so the sweep can measure how
often a loop was about to be unbounded. Every other refusal carries the rule, the tag, the class (a read floor's
`secret-path`, the destructive half's class), the tool and the policy in force - the deployed artefact's digest and
the receipt of its apply, or `bootstrap` with the paths looked in - so the refusals per 100 tool calls can be counted
per rule ([`harness-policy/deployed-policy.md`](harness-policy/deployed-policy.md)). A failed write is reported on
stderr and does not weaken the refusal.

**Provenance (item 824 S2).** Every line carries four fields, each a harness-side fact or `unknown`, never a value
the caller sets: `host` (`/etc/hostname`, the machine the refusal happened on), `task` (the hook's own session
binding, also the historical `item` field), and `dispatch` / `lane`, which are `unknown` today because no
harness-side fact establishes them (the dispatch is known only to the launcher that exports it and the harness
establishes no lane identity of its own; S3 issues the principal that will). `TELOS_DISPATCH_ID`, `TELOS_TASK_ID`
and `TELOS_LANE` are a caller's claim and are not recorded.

**No caller selects the record's path.** A process that clears or forges the lane variables - or sets `HOME`,
`XDG_STATE_HOME` or `TELOS_AUDIT_PATH` - finds the record where the harness put it. There is no owner exemption to
wear: the exemption was the absence of an environment variable, which any process can unset, so it is gone rather
than replaced by a shape. A `TELOS_AUDIT_PATH` set by any caller is refused and the attempt is itself recorded:

```json
{"ts":1766000000,"rule":"audit-path","tag":"[evidence]","class":"redirect","attempted":"/somewhere/else.jsonl","dispatch":"unknown","task":"unknown","item":"unknown","lane":"unknown","host":"<host>","tool":"write","policy":{"source":"bootstrap","looked":[…]}}
```

Stated limits: `$TELOS_HARNESS_DIR` is the harness's own state configuration (setting it moves all harness state,
not just this record), and a lane still runs as the owner's OS user, so it can truncate the record file directly -
moving the store out of its write reach is C3, a later slice. The tests are `telos-hook/tests/item_824_evidence.rs`.

### The mutation matrix (each control, the mutation that removes it, the row that goes red)

| control | mutation | red row |
|---|---|---|
| the loop phrase list | delete `"until green"` from `LOOP_PHRASES` | `claude -p "until green"` becomes allowed |
| the whole-word match | `contains_phrase` -> `lower.contains` | `Wait until cleanup completes.` is refused |
| the local bound | delete the `line_has_round_bound` window | the bounded rows without a standalone `max_rounds` line (for example `iterate until clean; rounds: 5`) are refused |
| the numeric bound | accept a bare count | `a_bound_is_numeric_and_a_bare_count_is_not_a_bound` fails on `7 round-trips` |
| the global bound | `is_global_bound` -> `false` | the `max_rounds: 8` header no longer covers distant loops |
| the write seam | drop `brief_refusal` from the edit branch | every refused `Write` row is allowed |
| the shell-write seam | drop `brief_refusal` from the candidate loop | `echo 'Loop until green.' > brief.md` is allowed |
| the inline seam | `BRIEF_FLAGS` -> `&[]` | `orca orchestration worker-start --spec "Loop until green."` is allowed |
| the `-p` scoping | treat every `-p` as a brief | `mkdir -p "until green"` is refused |
| the verdict mapping | `MERGE-READY` -> discard | `MERGE-READY` no longer accepts |
| the refine budget | accept a refine with no count | `MERGE-AFTER-DISPOSITION: fix it` is accepted |
| the zero-round close | allow `rounds left: 0` | the exhausted-budget row is a refine, not a close |
| the tag | `Refusal::new` -> no `[owner-floor ...]` prefix | every refused row loses its attribution |
| the audit | `Refusal::audited` -> `Refusal::new` | the audit line is empty in the gate
| the clause-local bound | accept any digit between a bound word and `rounds`, or drop the later-loop withdrawal | `max 2 attempts, rounds are unlimited` and `max 3 rounds, then keep going until green` become allowed |

### False positives a reviewer must clear (the allowed rows)

| input | why it is allowed |
|---|---|
| `Wait until the build finishes before reading the log.` | `until` with no loop phrase: a wait, not an iterate-until-good loop |
| `Do not merge until CI is green.` | sequencing prose; `until CI is green` is not in the closed phrase list |
| `The allow-list stays until the next release.` | ordinary prose |
| `Until further notice the pool is exhausted.` | ordinary prose |
| `Wait until cleanup completes.` | the whole-word match: `until clean` is not `until cleanup` |
| `# the guard remains until the next run` / `// we talked until late` | a comment with no loop phrase |
| `Never substitute or test Qwen3.6-35B-A3B where Qwen4 is named.` | the owner's model correction; it names no loop, so the `until` scan must not refuse it |
| `Do not stop until Qwen4 is tested.` | `until Qwen4 is tested` is not a loop phrase |
| `Loop until green.\nmax_rounds: 6` | a bounded loop |
| `Loop until green. max 3 rounds` | a bounded loop: `max N rounds` is a numeric bound |
| `iterate until clean; rounds: 5` | a bounded loop |
| `until the reviewer is satisfied, bounded by 4 rounds` | a bounded loop |
| `cat brief.md`, `grep -n 'until green' brief.md`, `sed -n '/until/p' brief.md` | reads, not writes or briefs |
| `git commit -m 'loop until green was the old wording (item-308-...)'` | a commit message quotes the phrase; `-m` is not a brief flag |
| `mkdir -p /repo/work` | `-p` is a brief only after `intent` or an agent runtime |
| `cat > brief.md <<'EOF'` with `We wait until the remote builder is free.` | a write with no loop phrase |

### Live-gate table

`telos-harness/tests/r_x_table.tsv`: **68 rows, 37 refused, 31 allowed**. Each control has its positive row (a
refused spelling) and its negative row (a bounded or non-loop spelling). The same rows run in process
(`telos-harness/tests/r_x_table.rs`) and through the REAL `telos-hook` binary (`telos-hook/tests/r_x_table.rs`: `gate`
on stdin, the Pi seam, and the in-process check), with a divergence test that fails if the three disagree and a tag
test that fails if a refusal does not name R-X.

## R-W — the lane-waiting floor

**Tag** `[owner-floor R-W]` · **rank** 1 (advisory) · **always on** (delivered as text: no hook can observe a lane's silence, so the enforcement is the snapshot, not a refusal).

### The rule

Do-while-waiting (Orca item 498): a lane that blocks on a resource — a box compile, a quota window, a review, a
seat — **names the block**, then either **continues** with the next step of its own deliverable that does not need
the blocked resource, or **releases its seat explicitly with a wake that re-seats it**. It never sits silent. This
is the lane-side duty that composes with R-B: R-B wakes or names a stalled worker from the system side; R-W is what
the lane itself does between the block and the wake.

### The floors it respects

1. A released seat is **re-seated by the queue instrument** — the coordinator's dispatch queue and stall sweep; the
   released capacity serves the queued work (item 496's roadrunner jobs). A lane does not hold a seat empty against
   the queue.
2. A lane **never starts a second box compile** to fill a wait; the pending compile resumes from its pick-up note.
3. A lane **never touches another item's writer** — not its worktree, branch or files — to fill a wait.

### The pick-up note and the receipt class

Before a long wait the lane leaves a pick-up note in its own worktree under `.item-<n>/` (never committed): the
exact command that is pending, the output file its result lands in, and the wake. A lane that did non-blocked work
during a wait **names it in its report**: what it did while X was pending. The full policy — rule, floors, note,
receipt, measurement — is [`telos-harness/policy/lane-waiting.md`](../telos-harness/policy/lane-waiting.md).

### The measurement

Zero silent-dormant lanes: a lane idle more than 60 minutes with activity `waiting` and no pick-up note. Every
blocked lane either continues or releases. The snapshot (per live lane: worker-read activity, age, pick-up notes)
is recorded with each run, with its method, so the caretaker can repeat it exactly.

## Applying a policy change (Orca item 547)

A floor policy change is a **reviewed diff in the policy table**, applied by **ONE command** - never JSON
pasted into a live path. The owner order is e14249; the first apply is item 504's R-C/R-P widening.

```sh
telos-hook policy check --placement <table.json> --remote-build <table.json>
telos-hook policy apply --placement <table.json> --remote-build <table.json> --record <receipt.json>
```

`check` validates every table with the same parser the hook uses. `apply` validates first, then installs
the tables at the paths the hook reads them from (`$XDG_CONFIG_HOME/telos/placement-policy.json`,
`$XDG_CONFIG_HOME/telos/remote-build-policy.json`; `/etc/telos/...` when the config dir is absent), and
writes the receipt.

**The guarantees, each one a unit test in `telos-harness/src/policy_apply.rs`:**

* **All-or-nothing.** Every table is read and validated before anything is written. One malformed row
  refuses the WHOLE apply - the other, valid tables are not applied either - because a policy is judged
  as a set, not row by row.
* **Atomic per file, rolled back across files.** A table is staged beside its destination with its final
  mode (0600) from creation, fsynced and renamed over it. If a later rename fails, every destination
  already renamed is restored from its original bytes, and the rollback report names each destination's
  outcome: a failed rollback is never silent, because it leaves a mixed policy set.
* **Recorded by the command itself.** The receipt carries the table in force's before hash, the after
  SHA-256, whether it changed, and the unified diff. It is printed, and written atomically to `--record`
  (0600). The diff carries the policy's values, so the receipt belongs where the policy belongs -
  **never in a public tree** (the owner rule of 2026-12-09).
* **No silent narrowing.** The guard reads the table IN FORCE - the resolved path chain, so an
  `/etc`-resident table is compared even when the config-dir path is absent - and compares parsed
  prefixes, not names: a segment that keeps its name but shrinks (a /24 to a /25), a new forbidden
  network or bridge, a new Webfold guest marker, a dropped guest exemption, or a remote-build host
  the live table names are all refusals. `--allow-narrow` names the reviewed exception. An unreadable
  live table refuses loudly; it is never treated as absent.
* **The documentation policy is refused.** `--allow-documentation` is needed to install the invented-vector
  policy, because on a recognised workstation the hook treats it as closed.
* **A LIVE apply is owner-only by construction.** It requires an interactive terminal (stdin and stderr
  are a tty), no agent-session environment (`TELOS_SESSION_ID`, `PI_SESSION_ID`, `CLAUDE_SESSION_ID`,
  `CODEX_SESSION_ID`), and a confirmation phrase typed at the controlling terminal that names the first
  12 hex of the after hash of every table being installed. An agent's non-interactive tool call has no
  terminal to type at; an agent-shaped invocation is refused before it can prompt. A sandbox or dry-run
  apply (no host path) does not need this.

**What the command covers, and what is no longer a code change.** R-C's `remote-build-policy.json` and R-P's
`placement-policy.json` are read at hook start, so they are tables `apply` installs - the hand-placed forms, which
T9 retires. Since T4, R-M's pools, R-X's phrases, R-P's map, R-C's remote-build record, the destructive-command
classes and the rule texts are also read at hook start from the **deployed, signed policy artefact** caretaker
applies ([`harness-policy/deployed-policy.md`](harness-policy/deployed-policy.md)): they change through a pull
request on caretaker's `policy/harness-policy.toml`, the forge's review, `caretakerctl policy sign` and `policy
apply` with a receipt, and a deployment - no rebuild. R-E's numbers still live in the rule source (T6's bundle).

**Who runs it.** The apply writes the owner-placed paths, so it is the owner's (or SRE acting for the
owner). An agent may run it only under R-P's placement rule: bytes from the private tree or a mechanical
derivation of them, the owner's written instruction on record, and a receipt - path, size, mode, sha256,
the instruction - on the item in the same turn. Otherwise the agent stages the table and the exact
command, and the owner runs it.

## R-I - the immutable scaffold (Orca item 824 S4)

**Tag** `[owner-floor R-I]`, and the policy files keep `[owner-floor R-C]`. The installed harness, the Pi adapter and
the session binding record are the lane's to read, never to write. The floors' policy files - the placement policy,
with the remote-build policy's existing protection - and the deployed harness policy with its key anchor are
refused under R-C. A write/edit payload naming one, a shell command naming one with anything but a read-only tool,
and a shell write candidate targeting one are all refused and recorded in the audit record (S2's shape). The
binding record is also signed (HMAC-SHA256 over its canonical JSON) and keyed to the Orca session, so a stripped or
re-pointed record is not a binding. The lane's own worktree is not a surface: it owns the checkout, only the
installed artefacts are immutable at run time. The measurement per surface and the stated limits are
[`harness-policy/immutable-scaffold.md`](harness-policy/immutable-scaffold.md).

## R-T - plain-text rich text (Operately task `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`)

**Tag** `[owner-floor R-T]`, rank 0, ALWAYS on (like R-P, R-M and R-X: it does not depend on recognising a
workstation, a task key or a harness), and the one floor whose call is neither a shell command nor an edit payload -
it is an interface tool's own input.

A record's rich-text field is stored as a rich-text wrapper: a `doc` node whose text holds the text, kept as a
JSON-encoded string. An agent that appends by writing back the value it just read stores a wrapper inside a wrapper;
each append adds a layer, the value grows past what the interface can return, and reads of that record begin to fail
with a gateway answer instead of the record.

### How the call is judged

The **effective** tool name decides, not the outer one.

1. **The prefix is stripped.** The harness exposes an interface tool under a prefix (`mcp__operately__`), and that
   prefix is the runtime's spelling, not the interface's: it is stripped before the name is looked up.
2. **A carried name decides, and the outer name does not.** When a call carries a field naming a tool -
   `operately_call`'s `tool`, an MCP `tools/call`'s `name` beside its `arguments` - that name decides. So a read
   whose own fields name a write is judged as that write, and a write whose own fields name a read is judged as that
   read. Both directions are rows in the table.
3. **The lookup is case-insensitive.** An all-caps spelling of a write is judged too.

### The inventory

The rule carries the interface's own list of the tools that write a rich-text field. It was read on **2026-12-24**
from the interface's own tool list - the list the interface's MCP server answers `tools/list` with - through the
harness's own MCP configuration. Every tool whose input schema carries a field the interface stores as rich text was
taken; two field names carry it, `description` and `content`. That gives **36 interface tools - 19 writing a
`description`, 17 writing a `content`**. The harness's own record-writing tool, `operately_record_work`, is carried
beside them: it takes a description and a description inside a task list, and the interface does not offer it - the
harness does.

**That list is a COPY of a reading, not the interface's live truth.** A copy goes stale the moment the interface adds
a tool, and a stale list fails OPEN: the new tool's nested descriptions get through and nobody notices. The standing
check beside it - `tools/owner-floors/description_tool_inventory_check.py` - re-reads the interface's own tool list
and reports every tool that carries a rich-text field and is not in the inventory, and every inventory entry the
interface no longer offers. It exits non-zero on a difference, and it has a self-test with a fixture for each
direction. **The check is what keeps the copy honest; the copy is what the floor judges by.**

### What it refuses

A write to a rich-text field whose value IS the stored wrapper. The value is a JSON object whose `type` is `doc`
(the type's value is judged trimmed and case-insensitively), **one of the wrapper's nodes on its own** - including a
text node whose text holds the stored wrapper, which is the shape a read returns once a layer has been peeled off it -
a fragment of its nodes, an array of them or of their encoded strings, a `content` that is one node object, a node
whose type is outside the first cut's list, or a string that parses to any of those; the wrapper's own keys are read
whatever their casing (`TYPE`, `Type`, `Text`). The refusal names the path, the tool and the way out.

### What it allows

A name that is not in the inventory passes - **every read passes**, and so does every tool the interface does not
offer. The runtime's own file tools pass too (`write`, `edit`, `multiedit`, `notebookedit`, `apply_patch` and every
other spelling), and **for a reason**: none of them is in the interface's inventory, because R-T is about interface
records and a file write does not touch one. That is a decision, not an oversight.

Plain text, an empty value, a number, a boolean, null, a JSON value that is not a document, a node with no payload, a
value that merely MENTIONS the wrapper shape in prose, another rich-text field beside the tool's own, and a shell
command line all pass.

### The bounds, stated

The field's key is found **up to 32 levels deep** in the input (the walk's bound), and its casing is not an escape.
Inside one value the classifier follows **at most 8 levels** - the JSON-string layers and the enclosing levels share
that budget - so a wrapper *nest* is caught at the first parse, a value JSON-encoded as a string 7 times over is still
caught, and one encoded 8 times over passes.

### The helper

`telos_harness::owner_floor::peel_description` peels a stored wrapper to the plain text inside it, layer after layer,
and returns a value that is not a wrapper unchanged - so a lane repairing a record can hand it any description it
read. It returns `Peeled { text, layers, complete }`: **the bound is not silent**. At most 8 layers are peeled; a
record with more layers comes back with `complete == false` and a `text` that is still a wrapper. Do not write that
text back as if it were plain: peel it again, and if it never completes, the record is the outage case this floor
exists for - report it to the owner rather than writing a partial repair. The floor refuses a partially peeled value,
so a lane that ignores the signal fails closed. `is_description_wrapper` is the classifier the floor itself judges by.

### The measurement it lands on

Before this rule existed the harness binary answered the seam with the interface's own description write and a
wrapper-shaped value:

```sh
telos-hook harness check --runtime pi --tool update_task_description \
  --input '{"task_id":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","description":"{\"content\":[{\"content\":[{\"text\":\"Definition of Done: refuse a nested description write\",\"type\":\"text\"}],\"type\":\"paragraph\"}],\"type\":\"doc\"}"}'
# {"decision":"allow"}   exit 0
```

The `operately_call` and `mcp__operately__update_task_description` spellings answered the same, and so did a
plain-text control. The seam did not refuse, so the rule belongs in the floor, and the table's refused rows are red
on a build without it.

### The table

`telos-harness/tests/r_t_table.tsv` - 226 rows, 174 refused and 52 allowed - names every spelling and boundary this
rule covers, the way the model-policy table does: every tool in the inventory, in each spelling the harness exposes it
(the bare name, the harness's `mcp__operately__` prefix, the `operately_call` wrapper) and in the all-caps spelling;
the name resolution in both directions; the shapes the classifier reads; the bounds (32 levels refused, 33 allowed;
7 JSON-string layers refused, 8, 9 and 12 allowed); plain text, an empty value, a number, a boolean, null, a JSON value
that is not a document, a prose mention of the shape, another rich-text field, a shell command line; the runtime's own
file tools; every read the interface offers; every unlisted name; and the two stated limits. It is run in process
(`telos-harness/tests/r_t_table.rs`) and through the REAL `telos-hook` binary (`telos-hook/tests/r_t_table.rs`),
with the same divergence and tag tests as the other tables; the tool name is passed through verbatim, so a row also
proves the floor does not depend on a runtime's spelling.

### The standing check on the inventory

`tools/owner-floors/description_tool_inventory_check.py` - one command, beside the floor's other tooling:

```sh
python3 tools/owner-floors/description_tool_inventory_check.py             # read the interface live and compare
python3 tools/owner-floors/description_tool_inventory_check.py --self-test  # the self-test (no network)
```

It prints a tool NAME when a tool drifted - a name is a name, and it is how the reader knows which tool drifted - and
no part of any VALUE: a value is a description or a body, and it is never printed.

### The deployed artefact

`telos-hook/fixtures/harness-policy.toml` carries an R-T `[[floors]]` row and an R-T `[[rules]]` row (the rule text
verbatim), added after the inventory was measured, and its digest is re-pinned in `telos-hook/tests/policy_reader.rs`.
The refusal itself is code and is always on; the rows are what make the artefact's inventory list the rule.

## The tables and the controls

| table | rows | refused | allowed |
|---|---|---|---|
| `telos-harness/tests/r_p_table.tsv` | 345 | 246 | 99 |
| `telos-harness/tests/r_m_table.tsv` | 231 | 146 | 85 |
| `telos-harness/tests/r_m_exhausted.tsv` (pinned clock) | 68 | 46 | 22 |
| `telos-harness/tests/r_x_table.tsv` | 68 | 37 | 31 |
| `telos-harness/tests/r_t_table.tsv` | 226 | 174 | 52 |

Each table is run twice: in process (`telos-harness/tests/r_{p,m,x,t}_table.rs`) and through the REAL `telos-hook`
binary (`telos-hook/tests/r_{p,m,x,t}_table.rs`) — `gate` on stdin, the pi seam, and the in-process check, with a
divergence test that fails if the three ever disagree, and a tag test that fails if a refusal does not name its rule.

`TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs a table against another build (used to prove the table is red on
main); `RP_REPORT=1` / `RM_REPORT=1` / `RT_REPORT=1` print one line per row.

`tools/owner-floors/` is the table's tooling (Orca item 331). `gen_tables.py` emits the three tables above from the
documentation vectors. `gen_count.py` runs it in memory and prints each table's row count and row count per expected
exit code. `exposure_scan.py` reads the tracked tree and must report 0 hits for private addresses, bridge names, CT
ids, host names, segment words paired with addresses and user paths; its pattern list carries no value. `twin_map.py`
is the record of how the vectors were derived from a tree that still carried real values: run it only against such a
ref, and `replace-text` only in a private clone, because that output names them.

## PROPOSED floors: R-N, R-S, R-L, R-O, R-H, R-V (the F7 rules)

Six floors are PROPOSED on the branch `twn-lloyd/proposal-five-failure-classes` (`docs/proposals/F7-RULES.md`, decision
records `docs/decisions/D-001`…`D-006`). They were drafted by an agent (AUTO-002/TELOS-RD-008:
MAY PROPOSE, a human decides) and are NOT binding until the owner merges. They sit in
`telos-harness/src/floor_f7.rs` and `telos-harness/src/drift.rs` beside the floors above. No
existing floor's rule text, threshold constant or policy file was edited. **Existing R-C test
material IS edited in place by this diff, disclosed rather than denied** (all forced by R-H's
named-box-run contract, intent preserved; recorded in D-005): five `box-run …` rows in
`r_c_table.tsv` and the `box-run-array` row in `r_c_shapes.tsv` gain `--host box`, two
`owner_floor.rs` test fixtures change `refused("box-run cargo test", …)` to
`refused("box-run --host box cargo test", …)`, and the constraint-delivery test's counts update
for the six new rules.

* **R-N real-before-result** — a result number in a provenance document or an outbound report
  carries a where-measured field (`[real <file sha256>]`, `[other_checkpoint <name>]`,
  `[fixture]`, `[projection]`, a claim row or a receipt); fixture/projection numbers may not be
  worded as the reference model's result; a perturbed receipt backs no number. Mechanical.
* **R-S split discipline** — comparisons and generalisation claims carry a split digest of the
  scored unit ids or the like-for-like phrase; two different digests in one comparison are
  refused; in-sample worded as predictive is refused. Mechanical.
* **R-L named ladders and traffic** — byte/capacity claims about KV or weights name the ladder
  and the artifact for bytes-per-unit; impossibility claims carry the traffic figure. Mechanical.
* **R-O drift and ownership** — advisory text here; mechanically `telos-hook drift-check`
  (`telos-hook/src/harness/drift_check.rs`, pure judgement in `telos_harness::drift`): merge-base
  bound, purged-dependency denylist, duplicate modules, evidence with no claim row, evidence not
  on the pushed ref. Exits 2; fails closed when it cannot judge.
* **R-H machine admission** — `box-run` names its host (unnamed picks the desktop; builds name
  `box-run --host box`); no builds on TWN-DESKTOP-LIAM; a desktop model run carries `--lease <id>`
  (presence checked; ACTIVITY is the machine-lease API's stated interface) and the guardrails:
  ≤ 4 jobs, nice 10, no `--workspace`/`--all-features`, `MemoryMax` ≥ 14G with
  `MemorySwapMax=0`, the watcher named (2.5 GiB). Mechanical.
* **R-V review verdicts** — a clean/zero-findings review names the fresh read-only reviewer
  session; a reviewer that did not run is `not_run`, never zero findings. Mechanical.

Their table is `telos-harness/tests/f7_table.tsv`, run in process
(`telos-harness/tests/f7_table.rs`) and through the REAL `telos-hook` binary
(`telos-hook/tests/f7_table.rs`), with the same divergence and tag tests as the floors above;
the drift gate is covered end to end against a real git repository
(`telos-hook/tests/drift_check.rs`).

## The standing check for nested rich-text descriptions

`tools/owner-floors/nested_description_check.py` walks the organisation's
records through the interface and reports every record whose description or
body is nested - a value holding a carried copy of a previous value, the shape
that grew a record's stored value past what the interface answers (Operately
task `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`). It is a gate: exit 1
on a failing finding, 0 clean, 2 when it could not walk or did not walk the
whole organisation. It prints names, kinds, layer counts, lengths and which of
the three carried shapes it found - a document that parses (a flatten repairs
it), one that does not (the inner document needs rebuilding first), a rich-text
array - and no part of any value.

A record is counted as inspected only when a value was read from it. A read
that answers without the record, a record with none of the value fields the
walk knows, and a listing that answers a shape the walk does not recognise are
findings, not passes; documents, links and files are read on their own; a
bounded walk (`--limit`) and a crashed walk exit 2. An outage-shaped answer (a
plain-text Bad Gateway body, a terminated response) is `unanswered`, distinct
from `oversize`, which is measured on a value that arrived.

**What runs it.** `tools/owner-floors/run_nested_check.sh` runs the walk at
the standing pace and files its output under
`$HOME/.cache/nested-description-check/` (outside the repository);
`tools/owner-floors/nested-description-check.timer` is a user timer that runs
it weekly (`OnCalendar=Sun *-*-* 03:17:00`, persistent). Enabling it takes one
command on the machine that holds the interface's key, with the `ExecStart`
path in `nested-description-check.service` pointed at the checkout:

    systemctl --user enable --now nested-description-check.timer

**The pace, and its cost.** The standing pace is 500 ms between calls
(`NESTED_CHECK_DELAY_MS` overrides it for a one-off run). One full walk
measured 6,669 interface calls - every record is read on its own, documents
and links included - and ran 50 minutes at a 300 ms pause; the standing pace
scales to about 80 minutes, roughly a third of the pace that refused an
unrelated user of the same key while a walk ran at full speed. The timer
states this cost beside the schedule. The walk opens a new connection for
every call; reusing one is the next lever if the pace has to come down
further.

**The thresholds.** The failing threshold is 1,000,000 stored characters: 16x
below the 16,000,000-character read the threshold lane measured as the first
failing read, and 3.50x above the largest value the live walk measured in a
healthy record (284,499 characters). The warning is 500,000 - above that
largest healthy value, so a warning marks a value larger than anything the
organisation has shown to be healthy; the earlier 250,000 sat below it and
warned on a healthy record. Both are in the check's own constants and can be
set through the environment or the flags; the walk's summary line always
prints the ones in force.

**The self-test.** `tools/owner-floors/test_nested_description_check.py` runs
over fixtures small enough to read: the three carried shapes and their
controls, a copy in a later leaf, one fixture record or listing per way a pass
was earned that should not be, and the gate's exit status in each state.
