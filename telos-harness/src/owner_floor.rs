//! The owner's corrections, compiled into the machine floor (Orca item 189).
//!
//! Pure functions over a tool call and a [`Host`]: no I/O, so every rule is tested with an injected host -- with one
//! exception, the placement policy ([`policy_on_host`]): R-P's policy is read from the host's config dir or `/etc` (or
//! given by `TELOS_PLACEMENT_POLICY_JSON`), because the private one is never compiled into a public build. The hook
//! (`telos-hook gate`, `telos-hook check-for-pi`) builds the host from the environment and calls [`check`] before any
//! harness state is read, so the verdict does not depend on a task key, a repository or `TELOS_HARNESS_GATE`.
//!
//! The DATA the floors judge by -- the model pools, the loop phrases, the placement map, the remote-build record, the
//! destructive-command classes, the rule texts -- is read from [`crate::policy_tables`]: the deployed, signed policy
//! artefact when the hook's reader installed one, else the compiled-in copies compiled into this file (the bootstrap
//! case, named in every refusal).
//!
//! Each rule is either MECHANICAL (a tool call is refused) or ADVISORY (delivered as text only); [`RULES`] says which,
//! and [`constraints`] puts both kinds into the harness constraint list so Claude Code, Codex, Pi and Peregrine all
//! receive them.
//!
//! * R-A reporting          mechanical lint on outbound reports (`orca orchestration ...`, `orca bot item comment`)
//! * R-B no idle            advisory
//! * R-W lane waiting       advisory: the do-while-waiting pattern (Orca item 498); the policy is
//!                          telos-harness/policy/lane-waiting.md
//! * R-C workstation        mechanical: local cargo/rustc/nix/docker/downloads and every JS runner (bun, npm, pnpm, yarn,
//!                          node, deno, vitest, tsc, ...; help and version forms excepted) on the workstation; over-cap local
//!                          sessions (tools only, the lead is exempt); running a memory sidecar directly
//! * R-D decide             advisory
//! * R-E CT/VM limits       mechanical: `pct|qm create|clone` without --cpuunits, --cpulimit and --memory
//! * R-F no memory stores   mechanical for writing an MCP server entry named memory*; the rest is advisory
//! * R-P placement          mechanical: a guest placement onto a forbidden segment (vmbr9, testwan, a VLAN 58 bridge, 192.0.2.0/24, 198.18.0.0/24), and any write into a deployment tree whose new text carries one
//! * R-M model pool         mechanical: starting or configuring an agent worker on a forbidden model pool (kimi-coding, kimi, moonshotai absolutely; the pools policy for the rest)
//! * R-X bounded loops      mechanical: a brief that describes an iterate-until-good loop with no numeric max_rounds,
//!                          and the three-way critic verdict (accept / refine with rounds left / discard)
//! * R-T description text   mechanical: a rich-text WRITE whose own rich-text field holds the stored rich-text wrapper
//!                          (a `doc` node, one of its nodes, or a string that parses to one) - writing back the value a
//!                          read returned adds a layer around it; the EFFECTIVE tool name decides, and it is looked up in
//!                          the interface's own inventory of the tools that write a rich-text field, so every read
//!                          passes; [`peel_description`] peels a wrapper to its plain text and says when it could not
//!                          finish
//!
//! R-P, R-M, R-X and R-T are ALWAYS on: unlike R-C they do not depend on recognising a workstation, because the segment a
//! guest lands on, the pool an agent runs on, the round budget an experiment loop spends and the shape a description is
//! written in are the owner's decisions wherever the call is made. All four are rank 0.

use std::path::Path;

use serde_json::{json, Value};

use crate::floor_f7;
use crate::policy_tables::{self, PolicyTables};
use crate::record::Constraint;

/// How a rule is enforced. Stated plainly in the delivered text so nobody mistakes advice for a gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enforcement {
    Mechanical,
    Advisory,
}

/// (id, enforcement, text). The text is what the agent reads. The compiled-in bootstrap table: what the floors
/// deliver when no policy is deployed (`policy_tables`); a deployed artefact's `[[rules]]` replaces it.
pub const RULES: &[(&str, Enforcement, &str)] = &[
    ("R-A", Enforcement::Mechanical, "Reporting: every undelivered part of a plan is stated with action, owner and an absolute-clock estimate; a slip is posted with its cause, next action and an absolute time BEFORE the target passes. Outbound reports that mention a slip without all three are refused. KNOWN LIMIT: a `--body-file` written earlier in the SAME shell command does not exist yet when the hook runs, so it is not linted then (it is linted when a later command names it). Reading status from the instruments before reporting is advisory."),
    ("R-B", Enforcement::Advisory, "No idle: a worker idle on an open task is woken, or its stall is named, in the same cycle. ADVISORY: no hook can observe idleness."),
    ("R-C", Enforcement::Mechanical, "Workstation protection: no cargo, rustc, nix, docker, vendor, fetch, clone or download runs on the workstation; builds run on the cluster: ssh to another host, box-run (runs on the remote builder) and pct exec over ssh. cargo-slot and cargo-slot2 build ON the workstation (they only gate memory), so they are refused like cargo. Package installs (pip, uv, npm, pnpm, yarn, bun), `git clone` and `gh repo clone` are refused too. So is every JavaScript runner (bun, bunx, npm, pnpm, yarn, corepack, node, deno, tsx, ts-node, vitest, jest, tsc, eslint, next, vite, webpack, rollup, esbuild and the other test, build and lint runners in JS_RUNNERS) whatever it is asked to do: test, check, build, lint, dev, `npm run <anything>`, `node file.js`, `bun file.ts`; only --help, -h, --version or -v as the ONLY argument is allowed. A run on the cluster (`ssh host bun test`, box-run, pct exec) stays allowed, and so does the ONE sanctioned remote build route: `cargo remote -- <cargo command> [args...]` (cargo-remote -> lore-submit -> lore-runner on the remote runner, microvm executor), the `cargo-remote` and `lore-submit` binaries, and ssh with the pinned known_hosts. ssh/scp/rsync are NOT gated by destination: reaching another host never builds here. Only a target that is THIS machine is refused (localhost spellings, loopback and IPv6 loopback, this machine's own hostname and interface addresses, and a -J/ProxyJump hop that lands on it), because that would run the command, and any build in it, locally. `remote_builders` in the policy is a ROUTING HINT only: it may be named in a refusal or the cargo-remote route, it never decides where ssh may go, and an empty or absent policy does not block ssh. Every refusal for cargo, rustc, nix, docker or a JS runner prints that command and the route. ADVISORY is the install default: it prints the route and ALLOWS the local build. STRICT refuses it, and is switched on ONLY by an owner-placed policy file read at hook start (`$XDG_CONFIG_HOME/telos/remote-build-policy.json`, or the system config path when that is absent; `TELOS_REMOTE_BUILD_POLICY_JSON` overrides), whose `owner` and `mode` are checked when it is read; an agent or a hook never writes it. A worker spec or launcher brief that asks for a build without the remote route is refused. R-C is ON by default on a recognised owner workstation (a desktop session, WAYLAND_DISPLAY or XDG_SESSION_TYPE x11/wayland and not a bare Xvfb DISPLAY, not over ssh, on the owner home layout or inside the Orca desktop app) and OFF on hosts with no display session (remote builders, containers, VMs, headless orca serve); TELOS_WORKSTATION=1 forces it on, TELOS_WORKSTATION_HOSTS lists hostnames, there is NO opt-out (an agent could give it to itself; the escape is the cluster: ssh to another host, box-run, pct exec) and a child agent runtime is not launched with a scrubbed environment (env -i, env -u WAYLAND_DISPLAY, TELOS_WORKSTATION=0 claude); every R-C refusal says which signal made it active. This is a command classifier, NOT a complete gate: not covered are `git fetch|pull`, commands built by `$(...)`, variables or scripts (a shell script that calls bun), `xargs`/`find -exec` launches, an `env -S` string, and any binary renamed or run through an interpreter other than sh/bash/zsh/dash/ksh/ash -c and eval. tests/r_c_table.tsv lists every spelling that is covered; a spelling that is not in the table is not known to be covered. Local agent sessions are capped (TELOS_LOCAL_SESSION_CAP, default 1: the lead); tools in an over-cap session are refused except ssh, scp, kill and the closing/inspecting orca subcommands (agent|terminal close, status, list, worktree ps, bot item|work|chats reads, orchestration check|reply and send --type status|reply), so a session can be closed but cannot launch more. MCP sidecars are thin bindings and are never run directly to probe them."),
    ("R-D", Enforcement::Advisory, "Decide, do not ask routine questions; escalate only a missing owner-held secret, naming its exact slot. ADVISORY: no hook can judge a question's necessity."),
    ("R-E", Enforcement::Mechanical, "Every new CT or VM is created with CPU and memory limits: `pct|qm create|clone` must carry --cpuunits, --cpulimit and --memory (cgroup v2 default weight is 100; use cpuunits 20 and a cpulimit for build workloads)."),
    ("R-F", Enforcement::Mechanical, "No separate memory stores: memory, session and folder search are iotaDB + telos + webfold search + agentvfs with conduit. Writing an MCP server entry named memory* or memoryfold* into a harness config is refused; creating other stores is ADVISORY."),
    ("R-P", Enforcement::Mechanical, "Placement: no Webfold guest is placed on a forbidden segment. WHAT R-P JUDGES BY IS A POLICY, NOT SOURCE: the forbidden networks and bridges, the forbidden VLAN, the allowed segments and the guest names live in telos-harness/policy/placement.json. A build of this repository carries the DOCUMENTATION policy (RFC 5737 and RFC 2544 addresses, invented bridges, VLANs and names) as its fallback, and the hook reads the private one at run time from $XDG_CONFIG_HOME/telos/placement-policy.json (or /etc/telos/placement-policy.json) - or TELOS_PLACEMENT_POLICY_JSON when it is set (at build time it is compiled in; at run time it overrides the files), which wins. This source names no real network; the policy in force is summarised at the end of this rule. A command that carries a --net<N> operand (pct set|create|restore|clone|move, qm set|create|clone, pvesh create .../lxc|qemu, or a bare --net<N>) is refused when the operand names a forbidden bridge, any bridge carrying the forbidden VLAN (vlan<N>, vmbr<N>, tag=<N>), or an ip=/gw= inside a forbidden network, and the target is a Webfold guest (a hostname the policy marks as one: a listed prefix, or a listed name). A placement that names NO hostname cannot be told apart from a Webfold guest, so it is REFUSED BY DEFAULT; it is allowed only with the explicit marker --webfold-segment=<segment> AND every bridge and address on the line inside that segment (the policy names each segment's VLAN bridges and network). A write into a deployment tree (any path with a deploy/ segment: deploy/**, *.yml, *.yaml, *.vars, *.env, *.env.*, *.toml and the README files under deploy/) is refused when its new text carries a literal address in a forbidden network, a bridge assignment naming a forbidden bridge, or the bare vlan<forbidden vlan> - through the write/edit tool payload and through the shell forms sed -i, tee (including a producer piped into it), cat >, printf >, echo >>, cp onto, mv onto, dd of= (reading if=), git apply and patch; a sed/perl substitution is judged on its replacement, and a BARE forbidden bridge in that replacement counts as the assignment. Exception: a repo may carry .telos/placement-allow (one `path OR line-matcher # reason` per line) so a README can say an address is forbidden; that file is read from the COMMITTED version only (git show HEAD:.telos/placement-allow) and it may only LOSE lines - a write whose new content carries a line that is not in the committed version is refused, a write that deletes lines is allowed, and if git is unavailable, the file is untracked or the comparison cannot be made the write is REFUSED (fail closed). Shell writes to it are refused outright because their new text cannot be read exactly. Reads stay allowed: pct config|list|status, ssh host ip addr, pings, the gateway of a forbidden network as the target of a read, addresses inside the allowed segments, and non-Webfold guests (an explicit non-Webfold hostname, or a guest id the policy lists). WITHOUT A POLICY THAT CAN JUDGE - no policy at the host paths and none compiled in, a policy that is present but does not parse, or the documentation policy on a recognised workstation - every placement and every deployment-tree write is REFUSED (fail closed) and the refusal says why; a documentation policy anywhere else is inert on real networks, which is the point of it. The floor judges the LOCAL command line whatever the remote end is, so `ssh host 'pct set ...'` is read too. NOT covered: a file written by an interpreter (python -c, node -e), a variable or $(...) that builds the operand, and a bridge named in a way this classifier cannot read; tests/r_p_table.tsv lists every spelling that is covered."),
    ("R-X", Enforcement::Mechanical, "Bounded experiment loops: a lane's brief MUST declare a numeric max_rounds for every iterate-until-good loop it contains (review rounds, box-gate round-trips, fix rounds, build retries). A brief whose text carries a loop phrase (until green, until it passes, until the reviewer is satisfied, re-run until, retry until, repeat until, loop until, iterate until, keep going until, until clean, until approved, until accepted, ...) with no explicit numeric bound in the same neighbourhood (max_rounds: N, rounds: N, at most N rounds, no more than N rounds, bounded by N rounds, N rounds max, <= N rounds) is REFUSED when it is written into a file (the write/edit payload, or a shell write: cat >, tee, printf >, sed -i) and when it is passed inline on a launcher command line (--spec, --brief, --prompt, --task, and -p after intent or an agent runtime). A bounded brief passes, and a legitimate use of 'until' that is not a loop phrase (wait until the build finishes, do not merge until CI is green, the file stays until the next run) passes. The three-way critic verdict is a typed contract ([`Verdict`]): MERGE-READY is accept; MERGE-AFTER-DISPOSITION is refine and MUST carry an explicit remaining-rounds count (rounds left: N); REJECT is discard with a reason. The budget counts DOWN across re-reviews of the same PR, and at zero the PR is closed with its trace kept - never re-opened for a further round without a new item. A verdict that is not one of these is malformed and refused. Every refused unbounded loop and every exhausted budget produces an audit JSONL event (loop phrase, lane, item, rounds), so the sweep can measure how often a loop was about to be unbounded. tests/r_x_table.tsv lists every spelling that is covered."),
    ("R-M", Enforcement::Mechanical, "Model pools: no agent worker is started or configured on a forbidden model pool. The floor triggers on exactly two things: (1) a COMMAND LINE that launches or configures an agent with a model operand - --model <id> (or --model=<id>, --agent <provider/model>) on ANY command, and -m <id> / -m<id> on a segment that launches a known agent runtime (pi, claude, claude-agent-teams, codex, opencode, orca, orca-ide, codebuddy, antigravity, goose, droid) - and (2) a WRITE (the write/edit payload, or a shell write form) whose new text carries a `model = \"...\"` / `model: \"...\"` configuration line. Everything else PASSES: cat, grep, rg, git log, git show, git blame, echo, printf to stdout, sed without -i, a read of the policy file, and a commit message or a comment that quotes a model. Naming kimi-coding/*, kimi/* or moonshotai/* is refused absolutely (the owner banned them; no override exists, not even in the policy file). Every other pool is governed by the versioned policy telos-harness/policy/pools.toml, compiled into the hook: a pool with state = \"exhausted\" and until = <RFC3339> is refused until that time passes (openai-codex and anthropic until 2026-12-11T13:00:00Z, opencode-go until 2026-12-26T00:00:00Z); a [[model]] with state = \"allowed\" is allowed (minimax/MiniMax-M4, minimax/MiniMax-M3, zai/glm-5.4, zai/glm-5.3, zai/glm-5.3-flash); a pool nobody has ruled on is REFUSED (unlisted). The policy file is the ONLY way to change a pool's state and it changes the way code changes: a commit, a review, a rebuild from main. Bare `pi` with no model is allowed - the session's configured model governs. A --model/-m/--hf-repo operand of a KNOWN serving binary (llama-server, llama-cli, llama-bench, vllm, sglang, python -m vllm, magnitude, strata) selects a checkpoint, not a pool, and an operand that is an EXISTING ABSOLUTE file path is a checkpoint too when no --provider composes it: neither is judged. A nonexistent path, a directory, a relative spelling or a provider-pinned operand is still refused, so a lane cannot smuggle an id as a fake path. tests/r_m_table.tsv lists every spelling that is covered."),
    ("R-N", Enforcement::Mechanical, "Real-before-result: a performance or quality number written into a claim-bearing document (claims, receipts, results, evidence, design notes, decision records) or sent to the owner or a pull request carries a where-measured field on its line: [real <file sha256>] for the reference model, [other_checkpoint <name>], [fixture], [synthetic] or [projection], or a citation of its claim row or receipt. Fixture, other-checkpoint and projection numbers stay advisory and are refused when worded as the reference model's result (\"the model decodes ...\"). A number backed by a receipt stamped perturbed is refused: re-measure in an idle window. Lines quoting a recorded incident (F7-nn, M-nn) or marked not_run are exempt. tests/f7_table.tsv lists every spelling that is covered."),
    ("R-S", Enforcement::Mechanical, "Split discipline: a comparison or generalisation claim (beats, wins, leads, vs, held-out, out-of-sample, predictive, generalises, ...) carrying a number states its split digest on the line (split=<digest>, [split <digest>]) or says the comparison is like-for-like on one split (same split, identical split, in-sample). A named split alone does not qualify. Two different split digests in one comparison are refused, and an in-sample number worded as predictive or held-out is refused outright. (classes: F7-03 fit-and-score-on-one-trace; F7-04 chat split compared against chatx.)"),
    ("R-L", Enforcement::Mechanical, "Named ladders and traffic: a byte or capacity claim about KV or weights names its ladder on the line (weight format, KV carrier, file rows: q4_k_xl, f16, gguf, per expert/position/layer) AND the artifact the bytes-per-unit comes from (receipt, claim row, evidence path). A statement that something cannot fit, is impossible or exceeds carries the traffic figure (bytes moved per token and from which tier). The weight ladder, the KV format and the file's own rows are three different things (F7-29). Machine-admission prose (MemoryMax, MemorySwapMax, systemd-run, watcher) is exempt."),
    ("R-O", Enforcement::Advisory, "Drift and ownership, mechanically checked by `telos-hook drift-check` (this floor delivers the text only; the check needs git): before a lane pull request or a done claim, run it. It refuses a branch whose merge base is behind the base ref beyond the bound (default 0), a purged dependency re-introduced (--deny-dep, apeiron: iotadb), a new module duplicating a file name the base already owns, evidence paths no claim row references, and receipt paths that do not resolve on the pushed ref. The claim-row clause is skipped, visibly, when no --claims register is supplied. (classes: F7-17; partially F7-06, F7-30, M-01.)"),
    ("R-H", Enforcement::Mechanical, "Machine admission: box-run names its host on every invocation (an unnamed box-run picks the desktop; the build host is `box-run --host box`). No builds, tests or compiles on TWN-DESKTOP-LIAM. A model run on the desktop carries --lease <id> (the token is checked here; its ACTIVITY is the telos-harness machine-lease API's, a stated limit) and passes the desktop guardrails: at most 4 jobs, nice 10, no --workspace/--all-features, and when wrapped in systemd-run a MemoryMax never below 14G with MemorySwapMax=0 and the memory watcher named on the command (stops at 2.5 GiB available). Reads (journalctl, status) are exempt. (classes: F7-10, F7-11, F7-15, F7-28.)"),
    ("R-I", Enforcement::Mechanical, "Immutable scaffold: the installed harness, the Pi adapter and the session binding record are the lane's to read, never to write. A lane's write to one is refused and recorded; a change goes through the reviewed path (the adapter's release and deploy, `telos-hook harness bind` for the binding, the caretaker policy artefact for the policy). The floors' policy files - the placement policy and the remote-build policy - keep R-C's protection, and the deployed harness policy and its key anchor are protected with them. The lane's own worktree is NOT a protected surface: it owns the checkout it develops in, and only the installed artefacts are immutable at run time (the control design of record, A2)."),
    ("R-V", Enforcement::Mechanical, "Review verdicts: a review claimed clean or zero-findings names the fresh read-only reviewer session ([reviewer <id>], reviewer:, or its session id). A reviewer that did not run is not_run, never zero findings: mark the review not_run instead. (anchor: the ledger's near-miss register, not a numbered incident - the stalled independent review is recorded as not_run; no ledger row carries a clean-review claim for R-V to fire on.)"),
    ("R-T", Enforcement::Mechanical, "Plain-text rich text: the interface stores a record's rich-text field - a task's or a project's `description`, a comment's or a discussion's `content`, a document's body - as a rich-text wrapper (a `doc` node whose text holds the text, kept as a JSON-encoded string), so a write to that field carries PLAIN TEXT, never a stored wrapper. A write that puts the stored wrapper into that field is REFUSED: the value is a JSON object whose type is `doc` (the type's value is judged trimmed and case-insensitively), one of the wrapper's nodes on its own - including a text node whose text holds the stored wrapper, which is the shape a read returns once a layer has been peeled off it - a fragment of its nodes, an array of them or of their encoded strings, or a string that parses to any of those; the wrapper's own keys are read whatever their casing. HOW THE CALL IS JUDGED: the EFFECTIVE tool name decides, not the outer one. The harness's prefix on an interface tool's name is stripped (`mcp__operately__`), and when a call carries a field naming a tool - `operately_call`'s `tool`, an MCP `tools/call`'s `name` beside its `arguments` - THAT name decides and the outer name does not: a read whose own fields name a write is judged as that write, and a write whose own fields name a read is judged as that read. The effective name is looked up in the inventory case-insensitively, so an all-caps spelling of a write is judged too. THE INVENTORY: the rule carries the interface's own list of the tools that write a rich-text field, read on 2026-12-24 from the interface's own tool list through the harness's MCP configuration: 36 interface tools - 19 writing a `description`, 17 writing a `content` - plus one harness-level tool, `operately_record_work`, which takes a description and a description inside a task list. That list is a COPY of that reading, not the interface's live truth; the standing check beside it (tools/owner-floors/description_tool_inventory_check.py) re-reads the interface's own list and reports every tool that carries a rich-text field and is not in the inventory, and every inventory entry the interface no longer offers. WHAT PASSES: a name that is not in the inventory passes - every read passes, and so does every tool the interface does not offer. The runtime's own file tools pass too (`write`, `edit`, `multiedit`, `notebookedit`, `apply_patch`, and every other spelling), and for a reason: none of them is in the interface's inventory, because R-T is about interface records and a file write does not touch one. Plain text, an empty value, a number, a boolean, null, a JSON value that is not a document, a node with no payload, a value that merely MENTIONS the wrapper shape in prose, another rich-text field beside the tool's own, and a shell command line all pass. THE BOUNDS: the field's key is found up to 32 levels deep in the input and its casing is not an escape; inside one value the classifier follows at most 8 levels - the JSON-string layers and the enclosing levels share that budget - so a wrapper nest is caught at the first parse, a value JSON-encoded as a string 7 times over is still caught, and one encoded 8 times over passes. THE HELPER: peel a stored wrapper with `telos_harness::owner_floor::peel_description`, which returns the text, the layers it peeled and `complete`; when `complete` is false the text is STILL a wrapper (the record has more layers than the helper peels), so peel again and, if it never completes, report the record to the owner instead of writing a partial repair. The floor refuses a partially peeled value, so it fails closed. R-T is ALWAYS on and rank 0, like R-P, R-M and R-X: it does not depend on recognising a workstation, a task key or a harness. KNOWN LIMIT: the floor judges the tool call's own rich-text field, so a value written through a shell command (a request to the interface built on a command line), a value an interpreter or a variable builds at run time, an `arguments` field that arrives as a JSON-encoded string, and a tool input that is itself a JSON string are NOT covered; tests/r_t_table.tsv names every spelling and boundary this rule covers."),
];

/// The rules as harness constraints. Mechanical ones are rank 0 with a `check`; advisory ones are rank 1 with none.
/// The texts are the deployed artefact's when one is in force, else the compiled-in ones (`policy_tables`).
pub fn constraints() -> Vec<Constraint> {
    let tables = policy_tables::tables();
    tables
        .rules()
        .into_iter()
        .map(|(id, enforcement, text)| Constraint {
            id: (*id).into(),
            rank: if enforcement == Enforcement::Mechanical {
                0
            } else {
                1
            },
            source: "owner rules".into(),
            text: format!(
                "{text}{} [{}]",
                // the policy in force is delivered with the rule: an agent on the owner's workstation reads the real
                // segments there, and the public source carries only the documentation map
                if id == "R-P" {
                    format!(
                        " [placement policy: {}]",
                        placement_summary(&delivered_placement())
                    )
                } else if id == "R-M" {
                    format!(" [model policy in force: {}]", pools_summary_of(&tables))
                } else {
                    String::new()
                },
                if enforcement == Enforcement::Mechanical {
                    "mechanical"
                } else {
                    "advisory"
                }
            ),
            check: (enforcement == Enforcement::Mechanical).then(|| format!("owner:{id}")),
        })
        .collect()
}

/// The facts the gate has about the machine, with no config file: injected so every recognition signal is a table row.
#[derive(Clone, Debug, Default)]
pub struct Signals {
    /// `TELOS_WORKSTATION` (non-empty): `1` forces R-C on; anything else is "unset". There is no opt-out: an agent could give it to itself.
    pub var: Option<String>,
    /// The hostname is listed in `TELOS_WORKSTATION_HOSTS`.
    pub host_listed: bool,
    /// An interactive desktop session: `WAYLAND_DISPLAY` set, or `XDG_SESSION_TYPE` x11 or wayland. A bare `DISPLAY` is NOT
    /// one: a headless `orca serve` runs under Xvfb (tenant-one, CT204: `DISPLAY=:100` and the owner home layout, no session type).
    pub display: bool,
    /// The session came in over ssh (`SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY`): a forwarded `DISPLAY` on a server is
    /// not a desktop.
    pub ssh: bool,
    /// An ancestor process runs from an Orca desktop AppImage mount (`/.mount_orca`): the desktop app's session tree,
    /// not a headless `orca serve`.
    pub orca_desktop: bool,
    /// The owner's home layout: `$HOME/orca/workspaces` is a directory.
    pub owner_home: bool,
}

impl Signals {
    /// Collect the signals. `env` reads a variable (empty counts as unset), `proc_root` is `/proc`, `home` the home
    /// directory, `hostname` the machine's, `pid` the process whose ancestors are examined.
    pub fn gather(env: &dyn Fn(&str) -> Option<String>, proc_root: &Path, home: Option<&Path>, hostname: &str, pid: u32) -> Signals {
        let set = |k: &str| env(k).map(|v| !v.trim().is_empty()).unwrap_or(false);
        Signals {
            var: env("TELOS_WORKSTATION").map(|v| v.trim().to_string()),
            host_listed: env("TELOS_WORKSTATION_HOSTS").map(|l| l.split(',').any(|h| h.trim() == hostname.trim() && !h.trim().is_empty())).unwrap_or(false),
            display: set("WAYLAND_DISPLAY") || matches!(env("XDG_SESSION_TYPE").as_deref().map(str::trim), Some("x11" | "wayland")),
            ssh: set("SSH_CONNECTION") || set("SSH_CLIENT") || set("SSH_TTY"),
            orca_desktop: ancestor_matches(proc_root, pid, |dir| in_orca_mount(dir)),
            owner_home: home.map(|h| h.join("orca/workspaces").is_dir()).unwrap_or(false),
        }
    }
}

/// Is the process at `dir` (a `/proc/<pid>`) running from an Orca desktop AppImage mount?
fn in_orca_mount(dir: &Path) -> bool {
    let exe = std::fs::read_link(dir.join("exe")).map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let argv0 = std::fs::read(dir.join("cmdline")).map(|b| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(&[])).into_owned()).unwrap_or_default();
    exe.contains("/.mount_orca") || argv0.contains("/.mount_orca")
}

/// Does `start` or any ancestor (bounded depth) satisfy `pred`? Reads `status` PPid lines under `proc_root`.
pub fn ancestor_matches(proc_root: &Path, start: u32, pred: impl Fn(&Path) -> bool) -> bool {
    let mut pid = start;
    for _ in 0..64 {
        if pid <= 1 {
            return false;
        }
        let dir = proc_root.join(pid.to_string());
        if pred(&dir) {
            return true;
        }
        let ppid = std::fs::read_to_string(dir.join("status")).ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PPid:").and_then(|v| v.trim().parse::<u32>().ok())));
        match ppid {
            Some(p) => pid = p,
            None => return false,
        }
    }
    false
}

/// Is R-C on, and why. The reason is printed with every R-C refusal so an exit 2 is attributable.
pub fn recognise(s: &Signals) -> (bool, &'static str) {
    match s.var.as_deref() {
        Some("1") => return (true, "TELOS_WORKSTATION=1 (forced on)"),
        _ => {}
    }
    if s.host_listed {
        return (true, "this hostname is listed in TELOS_WORKSTATION_HOSTS");
    }
    // The default: a desktop display session that did not come in over ssh, on the owner's home layout or inside the Orca
    // desktop app's process tree. No display session (remote builders, containers, VMs, a headless `orca serve`) is never
    // a workstation, whatever else is true of it.
    if s.display && !s.ssh && (s.owner_home || s.orca_desktop) {
        return (true, "default: desktop session recognised as the owner's workstation");
    }
    (false, "not a recognised workstation")
}

/// What the rules need to know about the machine and the session. Injected so tests are deterministic.
#[derive(Clone, Debug, Default)]
pub struct Host {
    /// This machine is the owner's workstation (R-C applies).
    pub workstation: bool,
    /// Why `workstation` is what it is (printed with every R-C refusal). Empty for an injected host.
    pub workstation_why: &'static str,
    /// Live local agent sessions, this one included.
    pub local_sessions: usize,
    /// The cap; 0 means "use the default of 1".
    pub session_cap: usize,
    /// This session is the lead (explicit marker).
    pub is_lead: bool,
    /// A lead marker exists at all. Without one the cap refuses nobody, so the rule can never lock out every session.
    pub lead_marked: bool,
    /// The placement policy R-P judges against (see [`Placement`]). The default is the documentation map.
    pub placement: Placement,
    /// The remote-build policy R-C judges against (see [`RemoteBuild`]). The default is advisory; strict is switched
    /// on only by an owner-placed policy.
    pub remote_build: RemoteBuild,
}

impl Host {
    /// From the environment: R-C is on when `TELOS_WORKSTATION=1`, when the hostname is listed in `TELOS_WORKSTATION_HOSTS`,
    /// or by default on a recognised desktop (see [`recognise`]); there is no opt-out. Also
    /// `TELOS_LOCAL_SESSION_CAP`, and the lead: `TELOS_LEAD_SESSION=1`, or the marker file
    /// `$HOME/.local/state/telos/lead-session` holding the PID of the lead session. The marker only counts while that PID
    /// is alive (a stale marker designates nobody, so the cap refuses nobody), and this process is the lead when that
    /// PID is one of its ancestors.
    pub fn from_env() -> Host {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let home = env("HOME");
        let signals = Signals::gather(&env, Path::new("/proc"), home.as_deref().map(Path::new), &hostname, std::process::id());
        let (workstation, workstation_why) = recognise(&signals);
        let proc = Path::new("/proc");
        let marker_pid = env("HOME")
            .and_then(|h| std::fs::read_to_string(Path::new(&h).join(".local/state/telos/lead-session")).ok())
            .and_then(|c| live_marker_pid(proc, &c));
        let env_lead = env("TELOS_LEAD_SESSION").map(|v| v == "1").unwrap_or(false);
        let is_lead = env_lead || marker_pid.map(|p| has_ancestor(proc, std::process::id(), p)).unwrap_or(false);
        Host {
            workstation,
            workstation_why,
            local_sessions: count_sessions_in(proc),
            session_cap: env("TELOS_LOCAL_SESSION_CAP").and_then(|v| v.parse().ok()).unwrap_or(0),
            is_lead,
            lead_marked: env_lead || marker_pid.is_some(),
            placement: placement_for(workstation),
            remote_build: remote_build_for(),
        }
    }
}

/// The PID in a lead marker, only if that process is alive under `proc_root`.
pub fn live_marker_pid(proc_root: &Path, content: &str) -> Option<u32> {
    let mut it = content.split_whitespace();
    let pid: u32 = it.next()?.parse().ok()?;
    let dir = proc_root.join(pid.to_string());
    if !dir.exists() {
        return None;
    }
    // PID reuse: a marker written as "<pid> <starttime>" must match the process's starttime; a bare pid must still be
    // an agent process (a reused pid is usually some other program).
    match it.next() {
        Some(t) => (starttime(&dir).as_deref() == Some(t)).then_some(pid),
        None => is_agent_process(&dir).then_some(pid),
    }
}

/// Is `target` an ancestor of (or equal to) `start` under `proc_root`? Reads `status` PPid lines; bounded depth.
pub fn has_ancestor(proc_root: &Path, start: u32, target: u32) -> bool {
    let mut pid = start;
    for _ in 0..64 {
        if pid == target {
            return true;
        }
        if pid <= 1 {
            return false;
        }
        let ppid = std::fs::read_to_string(proc_root.join(pid.to_string()).join("status"))
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PPid:").and_then(|v| v.trim().parse::<u32>().ok())));
        match ppid {
            Some(p) => pid = p,
            None => return false,
        }
    }
    false
}

/// Is the process at `dir` (a `/proc/<pid>`) an agent CLI? Claude Code runs as `.../claude/versions/<ver>`, so its `comm`
/// is the version string; the executable path (or `comm == claude`) identifies it. codex, pi and opencode are named by
/// `comm`. There is NO cmdline fallback: Orca's `orca-provider-exec` wrappers carry `--output-format stream-json` too and
/// are not sessions, so they are excluded by comm/argv0 before anything else.
fn is_agent_process(dir: &Path) -> bool {
    let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
    // Orca's wrapper. The kernel truncates `comm` to 15 bytes, so it reads `orca-provider-e`, never the full name:
    // match the truncated comm, the basename of either of the first two argv words (the wrapper may be run through
    // node), and the exe basename.
    const WRAPPER: &str = "orca-provider-exec";
    let base_is_wrapper = |s: &str| s.rsplit('/').next() == Some(WRAPPER);
    let argv_wrapper = std::fs::read(dir.join("cmdline"))
        .map(|b| b.split(|c| *c == 0).take(2).any(|w| base_is_wrapper(&String::from_utf8_lossy(w))))
        .unwrap_or(false);
    let exe_wrapper = std::fs::read_link(dir.join("exe")).map(|e| base_is_wrapper(&e.to_string_lossy())).unwrap_or(false);
    if comm.trim() == &WRAPPER[..15] || argv_wrapper || exe_wrapper {
        return false;
    }
    if matches!(comm.trim(), "claude" | "codex" | "pi" | "opencode") {
        return true;
    }
    if let Ok(exe) = std::fs::read_link(dir.join("exe")) {
        let exe = exe.to_string_lossy();
        if exe.contains("/claude/versions/") || exe.ends_with("/claude") {
            return true;
        }
    }
    false
}

/// Field 22 (starttime) of `/proc/<pid>/stat`.
fn starttime(dir: &Path) -> Option<String> {
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19).map(str::to_string)
}

/// Live local agent sessions under `proc_root`. An unreadable /proc counts as 0 (fail open for the cap only; every other
/// rule is unaffected).
pub fn count_sessions_in(proc_root: &Path) -> usize {
    let Ok(dir) = std::fs::read_dir(proc_root) else { return 0 };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|e| is_agent_process(&e.path()))
        .count()
}

/// A refused call: the rule id and the sentence the agent reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub rule: &'static str,
    pub message: String,
    /// The structured record a caller appends to the audit log (R-X); `None` for rules that do not audit.
    pub audit: Option<AuditEvent>,
}

impl Refusal {
    fn new(rule: &'static str, message: impl Into<String>) -> Refusal {
        Refusal { rule, message: format!("[owner-floor {rule}] {}", message.into()), audit: None }
    }

    fn audited(rule: &'static str, message: impl Into<String>, audit: AuditEvent) -> Refusal {
        Refusal { audit: Some(audit), ..Refusal::new(rule, message) }
    }
}

/// Split a shell command into segments of words, honouring single and double quotes (a quoted string is one word, so
/// `ssh host 'cargo build'` is the words `ssh`, `host`, `cargo build`). Separators are `;`, `&`, `|` and newline outside
/// quotes. This is a classifier, not a shell: `$(..)` and backticks are not expanded.
pub fn segments(command: &str) -> Vec<Vec<String>> {
    split_segments(command).into_iter().map(|(w, _)| w).collect()
}

/// [`segments`] plus the separator that FOLLOWS each segment: `|` (a pipe, also `|&`), `o` (`||`), `a` (`&&`), or the
/// separator character itself (`;`, `&`, newline). A word-initial unquoted `#` starts a comment that runs to the end of the
/// line, as in a shell: nothing in it is a command and a `<<` in it is not a heredoc.
pub fn split_segments(command: &str) -> Vec<(Vec<String>, char)> {
    let mut out: Vec<(Vec<String>, char)> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    have = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                        have = true;
                    }
                }
                ';' | '&' | '|' | '\n' => {
                    let sep = match c {
                        '|' if chars.peek() == Some(&'|') => {
                            chars.next();
                            'o'
                        }
                        '&' if chars.peek() == Some(&'&') => {
                            chars.next();
                            'a'
                        }
                        other => other,
                    };
                    if have {
                        words.push(std::mem::take(&mut cur));
                        have = false;
                    }
                    if !words.is_empty() {
                        out.push((std::mem::take(&mut words), sep));
                    }
                }
                '#' if !have => {
                    // a comment: skip to the end of the line (the newline itself is still a separator)
                    while chars.peek().map(|n| *n != '\n').unwrap_or(false) {
                        chars.next();
                    }
                }
                c if c.is_whitespace() => {
                    if have {
                        words.push(std::mem::take(&mut cur));
                        have = false;
                    }
                }
                c => {
                    cur.push(c);
                    have = true;
                }
            },
        }
    }
    if have {
        words.push(cur);
    }
    if !words.is_empty() {
        out.push((words, ' '));
    }
    out
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Wrappers that run the next command unchanged: skipped to find the real command word.
const WRAPPERS: &[&str] = &[
    "env", "nice", "time", "command", "exec", "nohup", "ionice", "sudo", "stdbuf", "timeout",
    // process/scheduling/namespace/sandbox launchers (item 495 fix round 3): each runs the next command unchanged
    "setsid", "taskset", "chrt", "flock", "script", "start-stop-daemon", "daemonize", "systemd-run", "unshare", "nsenter",
    "runuser", "su", "doas", "chroot", "firejail", "bwrap", "proot", "parallel", "watch", "at", "batch", "caffeinate",
];

/// One for an option in `options`, zero otherwise (a wrapper's value-taking option table reads as data).
fn one_of(opt: &str, options: &[&str]) -> usize {
    usize::from(options.contains(&opt))
}

/// How many words after `opt` are its value for `wrapper` (`timeout -s KILL 30 bun test`, `env -u FOO bun test`,
/// `sudo -u x npm test`). Zero for a flag and for `--opt=value`, whose value is inside the same word. A purely numeric
/// value (`nice -n 10`, `ionice -c 3`, `timeout -k 5`) is skipped by the numeric rule in [`command_of`], so only
/// non-numeric values are listed.
///
/// This table is the wrapper audit: an option that is NOT listed consumes nothing, so the next word is judged as the
/// command. A value-taking option missing from the table therefore HIDES the wrapped command (`bwrap --dev-bind / /
/// cargo build` was judged as `/`), which is why every entry is paired with a mutation-control case in the tests.
fn wrapper_value_words(wrapper: &str, opt: &str) -> usize {
    // `--chdir=/tmp`, `--private=/tmp`, `--userspec=0:0`: the value is already in this word.
    if opt.starts_with('-') && opt.contains('=') {
        return 0;
    }
    match wrapper {
        "sudo" => one_of(opt, &["-u", "-g", "-h", "-p", "-C", "-D", "-r", "-t", "-U"]),
        "env" => one_of(opt, &["-u", "-C", "--unset", "--chdir"]),
        "timeout" => one_of(opt, &["-s", "-k", "--signal", "--kill-after"]),
        "ionice" => one_of(opt, &["-c", "--class"]),
        "stdbuf" => one_of(opt, &["-i", "-o", "-e", "--input", "--output", "--error"]),
        "time" => one_of(opt, &["-f", "-o", "--format", "--output"]),
        "exec" => one_of(opt, &["-a"]),
        "taskset" => one_of(opt, &["-c", "--cpu-list"]),
        "chrt" => one_of(opt, &["-f", "-r", "-o", "-d", "-b", "-i", "-p", "-T", "-D", "-P", "-R"]),
        "script" => one_of(opt, &["-c", "-e", "-t", "-T", "-E", "-I", "-O", "-B"]),
        "start-stop-daemon" => one_of(opt, &["--exec", "--pidfile", "--user", "--group", "--chuid", "--name", "--startas", "--signal", "--retry", "--nicelevel"]),
        "daemonize" => one_of(opt, &["-p", "-u", "-c", "-e", "-o", "-l"]),
        "systemd-run" => one_of(opt, &["-p", "--property", "-u", "--unit", "--description", "--working-directory", "-E", "--setenv", "--slice", "--uid", "--gid"]),
        // bwrap: mount operations take SRC DEST (three for --overlay), --setenv takes VAR VALUE, --chmod takes
        // OCTAL PATH; --unshare-* are flags with no value. `--` ends the options (handled by command_of).
        "bwrap" => match opt {
            "--bind" | "--bind-try" | "--dev-bind" | "--dev-bind-try" | "--ro-bind" | "--ro-bind-try" | "--bind-fd"
            | "--ro-bind-fd" | "--file" | "--bind-data" | "--ro-bind-data" | "--symlink" | "--setenv" | "--chmod" => 2,
            "--overlay" => 3,
            "--args" | "--argv0" | "--userns" | "--userns2" | "--pidns" | "--uid" | "--gid" | "--hostname"
            | "--chdir" | "--unsetenv" | "--lock-file" | "--sync-fd" | "--remount-ro" | "--overlay-src"
            | "--tmp-overlay" | "--ro-overlay" | "--exec-label" | "--file-label" | "--proc" | "--dev"
            | "--tmpfs" | "--mqueue" | "--dir" | "--seccomp" | "--add-seccomp-fd" | "--block-fd"
            | "--userns-block-fd" | "--info-fd" | "--json-status-fd" | "--cap-add" | "--cap-drop" | "--perms"
            | "--size" => 1,
            _ => 0,
        },
        "unshare" => one_of(opt, &["-R", "--root", "-w", "--wd", "-S", "--setuid", "-G", "--setgid", "-l", "--load-interp", "--map-user", "--map-group", "--map-users", "--map-groups", "--propagation", "--setgroups", "--monotonic", "--boottime"]),
        "nsenter" => one_of(opt, &["-t", "--target", "-S", "--setuid", "-G", "--setgid", "-r", "--root", "-w", "--wd", "-W", "--wdns", "-N", "--net-socket"]),
        "runuser" => one_of(opt, &["-u", "-g", "-G", "-c", "--command", "-s", "-w"]),
        "su" => one_of(opt, &["-c", "--command", "-s", "-g", "-G", "-u", "-w"]),
        "doas" => one_of(opt, &["-u", "-C"]),
        // firejail and chroot take their value with `=` (`--private=/tmp`, `--userspec=0:0`); the separated forms are
        // accepted by getopt for chroot's --userspec/--groups, so those consume one word.
        "firejail" => one_of(opt, &["--profile", "--net", "--ip", "--seccomp", "--caps", "--whitelist", "--read-only"]),
        "chroot" => one_of(opt, &["--userspec", "--groups"]),
        "proot" => one_of(opt, &["-b", "--bind", "-r", "--rootfs", "-w", "--cwd", "-R", "-q", "--qemu", "-l", "--link"]),
        "parallel" => one_of(opt, &["-j", "--jobs", "-S", "--sshlogin", "--sshloginfile", "-a", "--arg-file"]),
        "watch" => one_of(opt, &["-n", "--interval", "-d", "--differences"]),
        "caffeinate" => one_of(opt, &["-t", "-w"]),
        _ => 0,
    }
}

/// The command word of a segment, past env assignments, transparent wrappers and group openers (`(`, `{`, `!`); plus the
/// words after it. `command -v|-V x` only looks `x` up, so it has no command word.
pub fn command_of(words: &[String]) -> Option<(&str, &[String])> {
    command_of_with(words, None)
}

/// [`command_of`] with one `(wrapper, option)` value rule suppressed: the mutation control. A table row must find the
/// wrapped command with the real rule and NOT with the mutant, so deleting that rule from the table fails the control.
fn command_of_with<'a>(words: &'a [String], mutant: Option<(&str, &str)>) -> Option<(&'a str, &'a [String])> {
    let mut i = 0;
    while i < words.len() {
        let w = words[i].trim_start_matches('(');
        if w.is_empty() || w == "{" || w == "!" {
            i += 1;
            continue;
        }
        let is_assign = w.contains('=') && !w.starts_with('-') && w.split('=').next().map(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).unwrap_or(false);
        let wrapper = base(w);
        if is_assign || WRAPPERS.contains(&wrapper) {
            i += 1;
            // `start-stop-daemon --exec PATH -- ARGS`: the command is PATH, with ARGS after `--`.
            if wrapper == "start-stop-daemon" {
                let mut j = i;
                let mut exec = None;
                while j < words.len() {
                    match words[j].as_str() {
                        "--exec" | "--startas" => {
                            exec = words.get(j + 1).map(String::as_str);
                            j += 2;
                        }
                        "--" => return exec.map(|e| (base(e), &words[j + 1..])),
                        _ => j += 1,
                    }
                }
                if let Some(e) = exec {
                    return Some((base(e), &[]));
                }
            }
            // `nice -n 10`, `ionice -c 3`, `sudo -u x`, `timeout -s KILL 30`: skip dash options and their values.
            // `--` ends the options: the next word is the command, even if it starts with a dash.
            while i < words.len() && words[i].starts_with('-') {
                let opt = words[i].as_str();
                i += 1;
                if opt == "--" {
                    break;
                }
                if wrapper == "command" && matches!(opt, "-v" | "-V") {
                    return None;
                }
                let mut values = if mutant == Some((wrapper, opt)) { 0 } else { wrapper_value_words(wrapper, opt) };
                if values == 0 && i < words.len() && words[i].chars().all(|c| c.is_ascii_digit()) {
                    values = 1;
                }
                i = (i + values).min(words.len());
            }
            // `timeout 30 cargo build`: the duration
            if wrapper == "timeout" && i < words.len() && words[i].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                i += 1;
            }
            // `chroot DIR cmd`, `flock FILE cmd`, `at TIME cmd`: one positional operand before the command.
            if matches!(wrapper, "chroot" | "flock" | "at") && i < words.len() && !words[i].starts_with('-') {
                i += 1;
            }
            continue;
        }
        return Some((base(w), &words[i + 1..]));
    }
    None
}

/// A command hidden inside a wrapper's argument: `script -c STR`, `su -c STR`, `runuser -c STR`, `flock -c STR`,
/// `bwrap|firejail|proot ... -- CMD`. The wrapper is found past assignments and earlier wrappers.
fn wrapper_payloads(words: &[String]) -> Vec<String> {
    let Some(pos) = words
        .iter()
        .position(|w| matches!(base(w), "script" | "su" | "runuser" | "flock" | "bwrap" | "firejail" | "proot"))
    else {
        return Vec::new();
    };
    let words = &words[pos..];
    let value_after = |flag: &str| -> Option<String> { words.iter().position(|x| x == flag).and_then(|i| words.get(i + 1)).cloned() };
    match base(words[0].as_str()) {
        "script" | "su" | "runuser" | "flock" => value_after("-c").or_else(|| value_after("--command")).into_iter().collect(),
        _ => words
            .iter()
            .position(|x| x == "--")
            .map(|i| vec![words[i + 1..].join(" ")])
            .unwrap_or_default(),
    }
}

/// The variables the gate reads to recognise the workstation (and the opt-in variables). A launch that changes them for a
/// child agent runtime would run that runtime's gate with R-C off, so on a workstation it is refused (item 220: there is no
/// agent-reachable opt-out). The escapes that already pass are `box-run`, `ssh`, `pct exec`.
fn is_recognition_var(name: &str) -> bool {
    name.starts_with("TELOS_WORKSTATION")
        || name == REMOTE_BUILD_POLICY_ENV
        || matches!(name, "WAYLAND_DISPLAY" | "XDG_SESSION_TYPE" | "XDG_CONFIG_HOME" | "SSH_CONNECTION" | "SSH_CLIENT" | "SSH_TTY" | "HOME")
}

/// Agent runtimes and the orchestrator that starts them: each one runs its own gate from its own environment.
const AGENT_RUNTIMES: &[&str] = &["claude", "codex", "pi", "opencode", "orca", "orca-ide"];

/// Does the part of a segment before the command word clear or change the recognition variables: an assignment
/// (`WAYLAND_DISPLAY= claude`), `env -i|--ignore-environment|-`, `env -u VAR|--unset VAR|--unset=VAR`?
fn scrubs_recognition(prefix: &[String]) -> bool {
    let mut in_env = false;
    let mut k = 0;
    while k < prefix.len() {
        let w = prefix[k].trim_start_matches('(');
        if base(w) == "env" {
            in_env = true;
        } else if let Some((name, _)) = w.split_once('=').filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            if is_recognition_var(name) {
                return true;
            }
        } else if in_env {
            match w {
                "-i" | "--ignore-environment" | "-" => return true,
                "-u" | "--unset" => {
                    if prefix.get(k + 1).map(|v| is_recognition_var(v)).unwrap_or(false) {
                        return true;
                    }
                }
                _ => {
                    if w.strip_prefix("--unset=").map(is_recognition_var).unwrap_or(false) || w.strip_prefix("-u").filter(|r| !r.is_empty() && !r.starts_with('-')).map(is_recognition_var).unwrap_or(false) {
                        return true;
                    }
                }
            }
        }
        k += 1;
    }
    false
}

/// `export|unset NAME...` of a recognition variable: pointless unless a later command in the same shell inherits it.
fn changes_recognition_var(cmd: &str, args: &[String]) -> bool {
    matches!(cmd, "export" | "unset") && args.iter().any(|a| is_recognition_var(a.split('=').next().unwrap_or("")))
}

/// Commands that run on or talk to another machine, or are not builds. `cargo-slot` and `cargo-slot2` are deliberately
/// NOT here: they build on the workstation and only gate its memory. `box-run` runs its command on the remote builder.
const CLUSTER_TOOLS: &[&str] = &["ssh", "scp", "rsync", "box-run", "lane-status", "orca", "orca-ide", "gh", "git", "pct", "qm", "kill"];

fn has_arg(args: &[String], any: &[&str]) -> bool {
    args.iter().any(|a| any.contains(&a.as_str()))
}

/// JavaScript package managers, runtimes, bundlers, compilers, test runners and linters (Orca item 220). On the
/// workstation each of these is refused unless it is a help or version form ([`js_help_or_version`]): a test, check,
/// build, lint, dev server, `npm run <anything>`, `node file.js` or `bun file.ts` is the same memory hog `cargo` is, and a
/// list of verbs cannot know what a package script compiles. One entry per runner, each with its own row in
/// `tests/r_c_table.tsv`.
const JS_RUNNERS: &[&str] = &[
    "bun", "bunx", "npm", "pnpm", "pnpx", "yarn", "yarnpkg", "corepack", "node", "nodejs", "deno", "tsx", "ts-node", "ts-node-esm", "vitest", "jest", "tsc",
    "tsc-watch", "eslint", "next", "nuxt", "nuxi", "vite", "webpack", "webpack-cli", "rollup", "esbuild", "parcel", "tsup", "turbo", "nx", "mocha", "ava",
    "playwright", "cypress", "prettier", "biome", "stylelint", "astro", "babel", "swc", "gulp", "grunt", "ng", "react-scripts", "gatsby", "storybook", "lerna",
    "rspack", "remix", "svelte-kit", "svelte-check", "vue-tsc", "wrangler", "nodemon", "prisma", "drizzle-kit", "postcss", "tailwindcss", "sass", "pm2", "knip",
    "vitepress", "docusaurus", "serve", "http-server", "concurrently", "npm-run-all", "tsserver",
];

/// A word of a classified command without a trailing redirection (`test>log` is `test`) or a closing group (`)`).
fn js_arg(a: &str) -> &str {
    a.split(['>', '<']).next().unwrap_or("").trim_end_matches([')', '}'])
}

/// `--help`, `-h`, `--version` or `-v` as the ONLY argument (redirections do not count). Anything else is a run: a flag
/// after a script (`node build.js -v`, `bun run build -- --help`) is that script's argument, and a flag before one
/// (`grunt -v build`, `ava -v`, `npm -v test`) does not stop the tool from running the rest.
fn js_help_or_version(name: &str, args: &[String]) -> bool {
    let mut real = args.iter().filter(|raw| {
        let a = js_arg(raw);
        !(a != raw.as_str() && (a.is_empty() || a.chars().all(|c| c.is_ascii_digit()))) // a redirection (`> out`, `2>/dev/null`)
    });
    match (real.next(), real.next()) {
        (Some(only), None) => match js_arg(only) {
            "--help" | "-h" | "--version" => true,
            "-v" => !matches!(name, "ava" | "grunt"), // ava and grunt spell --verbose `-v`: that runs
            _ => false,
        },
        _ => false,
    }
}

fn js_refusal(name: &str, args: &[String]) -> bool {
    JS_RUNNERS.contains(&name) && !js_help_or_version(name, args)
}

/// curl writes a file with `-o FILE`, `-O`, `--output FILE`, `--remote-name`, `--remote-name-all`, or either short flag
/// inside a cluster (`-sSLo x`, `-sO`, `-ox`). A cluster is read left to right and stops at a flag that takes a value
/// (`-XPOST`, `-HAccept:o`), whose rest is that value. An output to `/dev/null` writes nothing (a status probe).
fn curl_downloads(args: &[String]) -> bool {
    let to_null = |v: Option<&String>| v.map(String::as_str) == Some("/dev/null");
    for (i, a) in args.iter().enumerate() {
        let a = a.as_str();
        if matches!(a, "--remote-name" | "--remote-name-all") {
            return true;
        }
        if a == "--output" {
            if !to_null(args.get(i + 1)) {
                return true;
            }
            continue;
        }
        if let Some(v) = a.strip_prefix("--output=") {
            if v != "/dev/null" {
                return true;
            }
            continue;
        }
        if a.len() > 1 && a.starts_with('-') && !a.starts_with("--") {
            for (j, c) in a[1..].char_indices() {
                if c == 'O' {
                    return true;
                }
                if c == 'o' {
                    let rest = &a[1 + j + 1..];
                    let null = if rest.is_empty() { to_null(args.get(i + 1)) } else { rest == "/dev/null" };
                    if !null {
                        return true;
                    }
                    break;
                }
                if "AbcCdDeEFHKmPQrTuUwXxyYzt".contains(c) {
                    break;
                }
            }
        }
    }
    false
}


/// The inner command of `sh -c '...'`, `bash -lc '...'`, `sh -ec '...'`: the word after the first option cluster that
/// contains `c`.
fn shell_inner(args: &[String]) -> Option<&String> {
    let i = args.iter().position(|a| a == "-c" || (a.starts_with('-') && !a.starts_with("--") && a.len() > 2 && a[1..].chars().all(|c| c.is_ascii_alphabetic()) && a.contains('c')))?;
    args.get(i + 1)
}

fn workstation_refusal(cmd: &str, args: &[String], builders: &[&str]) -> Option<String> {
    let name = cmd;
    // The sanctioned remote route (cargo-remote through lore-submit to lore-runner on the remote runner) is never a local build.
    if is_sanctioned_remote(name, args) {
        return None;
    }
    let clones = (name == "git" && args.first().map(String::as_str) == Some("clone")) || (name == "gh" && args.first().map(String::as_str) == Some("repo") && args.get(1).map(String::as_str) == Some("clone"));
    if CLUSTER_TOOLS.contains(&name) && !clones {
        // ssh/scp/rsync are cluster tools: not gated by destination. Only a target that is THIS machine is refused,
        // because that would run the command (and any build in it) here. The policy's remote_builders are hints only.
        return if matches!(name, "ssh" | "scp" | "rsync") {
            let own_name = own_hostname();
            let own = own_addresses(&own_name);
            self_target_refusal(name, args, builders, &own_name, &own)
        } else {
            None
        };
    }
    let js = js_refusal(name, args);
    let refused = clones
        || js
        || match name {
            "cargo" | "rustc" | "rustup" | "nix" | "nix-build" | "nix-shell" | "nix-env" | "docker" | "podman" | "docker-compose" | "wget" | "npx" => true,
            "pip" | "pip3" | "pipx" => has_arg(args, &["install"]),
            "uv" => has_arg(args, &["install", "add", "sync", "pip", "tool"]),
            "npm" | "pnpm" | "yarn" | "bun" => has_arg(args, &["install", "i", "add", "ci"]),
            "curl" => curl_downloads(args),
            n if n.starts_with("cargo-") => true,
            _ => false,
        };
    refused.then(|| {
        if js && !(matches!(name, "npm" | "pnpm" | "yarn" | "bun") && has_arg(args, &["install", "i", "add", "ci"])) {
            format!("`{name}` runs JavaScript tooling (test, check, build, lint, dev, a package script, a bundle or a script file) ON the workstation, so it is refused like cargo: run it on the cluster (ssh to another host, box-run, or pct exec over ssh). Only --help, -h, --version or -v as the only argument is allowed here. {SANCTIONED_REMOTE_COMMAND}. {}.", remote_route())
        } else if name.starts_with("cargo-slot") {
            format!("`{name}` builds ON the workstation (it only gates memory), so it is refused like cargo: run the build on the cluster (ssh to another host, box-run, or pct exec over ssh). {SANCTIONED_REMOTE_COMMAND}. {}.", remote_route())
        } else if remote_route_applies(name, args) {
            remote_route_message(name)
        } else {
            format!("`{name}` is not run on the workstation: run it on the cluster (ssh to another host, box-run, or pct exec over ssh). No cargo, rustc, nix, docker, package install, vendor, fetch, clone or download here.")
        }
    })
}

/// R-E: the whole command text is scanned, quotes included, because `ssh host 'pct create ...'` still creates a CT.
/// `create` must carry the three limits itself; `clone` accepts none of them, so a clone must be chained with a
/// `pct set|qm set` in the same command text that carries them.
fn limits_refusal(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    let missing = |lower: &str| -> Vec<&'static str> {
        ["--cpuunits", "--cpulimit", "--memory"].into_iter().filter(|f| !flag_has_number(lower, f)).collect()
    };
    for kind in ["pct", "qm"] {
        if lower.contains(&format!("{kind} create")) {
            let m = missing(&lower);
            if !m.is_empty() {
                return Some(format!("a CT/VM is created without {}: pass --cpuunits (20 for build workloads), --cpulimit and --memory with numbers.", m.join(", ")));
            }
        }
        if lower.contains(&format!("{kind} clone")) {
            let m = missing(&lower);
            if !lower.contains(&format!("{kind} set")) || !m.is_empty() {
                return Some(format!("`{kind} clone` accepts no --cpuunits/--cpulimit/--memory: chain `&& {kind} set <id> --cpuunits N --cpulimit N --memory N` in the SAME command so the clone is limited (missing: {}).", if m.is_empty() { format!("a `{kind} set`") } else { m.join(", ") }));
            }
        }
    }
    None
}

fn flag_has_number(text: &str, flag: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(flag) {
        let rest = &text[from + i + flag.len()..];
        let rest = rest.strip_prefix('=').or_else(|| rest.strip_prefix(' ')).unwrap_or("");
        if rest.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            return true;
        }
        from += i + flag.len();
    }
    false
}

fn word_set(text: &str) -> Vec<String> {
    text.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn has_clock(text: &str) -> bool {
    let b = text.as_bytes();
    let hhmm = (0..b.len().saturating_sub(3)).any(|i| {
        b[i].is_ascii_digit() && (b[i + 1] == b':' && b[i + 2].is_ascii_digit() && b[i + 3].is_ascii_digit() || (b[i + 1].is_ascii_digit() && i + 4 < b.len() && b[i + 2] == b':' && b[i + 3].is_ascii_digit() && b[i + 4].is_ascii_digit()))
    });
    let iso = (0..b.len().saturating_sub(9)).any(|i| {
        b[i..i + 4].iter().all(u8::is_ascii_digit) && b[i + 4] == b'-' && b[i + 5].is_ascii_digit() && b[i + 6].is_ascii_digit() && b[i + 7] == b'-' && b[i + 8].is_ascii_digit() && b[i + 9].is_ascii_digit()
    });
    let words = word_set(text);
    let zone = words.iter().any(|w| matches!(w.as_str(), "aedt" | "aest" | "utc" | "gmt" | "z"));
    iso || (hhmm && zone)
}

/// A report is about a slip when it says so: the word slip/slipped/slips/slipping, or a phrase naming a missed or late
/// target. A bare `delay` or `delayed` (a TCP delay, a delayed ack) is NOT a slip.
fn is_slip(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words = word_set(text);
    words.iter().any(|w| matches!(w.as_str(), "slip" | "slips" | "slipped" | "slipping"))
        || ["missed target", "missed the target", "missed deadline", "missed the deadline", "late against", "running late", "behind schedule", "past the target", "past target"]
            .iter()
            .any(|p| lower.contains(p))
}

/// R-A: a report that mentions a slip must carry a cause, a next action and an absolute time.
pub fn lint_report(text: &str) -> Result<(), String> {
    if !is_slip(text) {
        return Ok(());
    }
    let words = word_set(text);
    let lower = text.to_ascii_lowercase();
    let mut missing = Vec::new();
    if !(words.iter().any(|w| matches!(w.as_str(), "cause" | "because" | "due")) ) {
        missing.push("a cause (\"cause: ...\")");
    }
    if !(lower.contains("next action") || lower.contains("next step") || lower.contains("next:")) {
        missing.push("a next action (\"next action: ...\")");
    }
    if !has_clock(text) {
        missing.push("an absolute time (e.g. 21:00 AEDT or 2026-12-05)");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("a slip report must state {}.", missing.join(", ")))
    }
}

/// The text flags whose value is a report, and the flags that name a file holding one.
const REPORT_FLAGS: &[&str] = &["--body", "--text", "--question", "--subject"];
const REPORT_FILE_FLAGS: &[&str] = &["--body-file", "--text-file", "--question-file"];
/// A named report file is read up to this many bytes.
const REPORT_FILE_MAX: u64 = 64 * 1024;

fn read_bounded(path: &str) -> Option<String> {
    use std::io::Read;
    if path == "-" || path.is_empty() {
        return None;
    }
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(REPORT_FILE_MAX).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn report_texts(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let inline = REPORT_FLAGS.iter().find_map(|f| w.strip_prefix(&format!("{f}=")).map(str::to_string));
        let file = REPORT_FILE_FLAGS.iter().find_map(|f| w.strip_prefix(&format!("{f}=")).map(str::to_string));
        if let Some(v) = inline {
            out.push(v);
        } else if let Some(p) = file {
            out.extend(read_bounded(&p));
        } else if REPORT_FLAGS.contains(&w.as_str()) {
            if let Some(v) = words.get(i + 1) {
                out.push(v.clone());
            }
        } else if REPORT_FILE_FLAGS.contains(&w.as_str()) {
            if let Some(p) = words.get(i + 1) {
                out.extend(read_bounded(p));
            }
        }
    }
    out
}

fn is_report_command(cmd: &str, args: &[String]) -> bool {
    cmd == "orca" && matches!(args.first().map(String::as_str), Some("orchestration") | Some("bot"))
}

/// R-F: an MCP server entry named memory* in a harness config. TOML: a `[mcp_servers.memory*]` table. JSON: a key
/// `"memory*"` whose value is an object that opens with a server field (`command`, `url`, `type`, `args`, `transport`);
/// a `"command"` elsewhere in the edit (hook entries use it) is not enough.
fn memory_server_entry(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("[mcp_servers.memory") {
        return true;
    }
    let mut from = 0;
    while let Some(p) = lower[from..].find("\"memory") {
        let start = from + p + 1;
        let Some(q) = lower[start..].find('"') else { break };
        let after = lower[start + q + 1..].trim_start();
        from = start + q + 1;
        let Some(after) = after.strip_prefix(':') else { continue };
        let Some(after) = after.trim_start().strip_prefix('{') else { continue };
        let Some(after) = after.trim_start().strip_prefix('"') else { continue };
        let key: String = after.chars().take_while(|c| *c != '"').collect();
        if matches!(key.as_str(), "command" | "url" | "type" | "args" | "transport") {
            return true;
        }
    }
    false
}

/// R-F for shell: a command that writes a known harness settings file (a `>` redirect whose target is one, `tee`,
/// `sed -i`, `jq`, `cp`, `mv`, `perl`) and names a memory* server. A classifier on the command text, not a parser.
fn memory_config_write(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    const TARGETS: &[&str] = &["settings.json", "settings.local.json", ".claude.json", "config.toml", "mcp.json", "mcp_config.json"];
    if !TARGETS.iter().any(|t| lower.contains(t)) {
        return false;
    }
    let names_memory = lower.contains("memoryfold") || lower.contains("mcp_servers.memory") || lower.contains("\"memory") || lower.contains("\\\"memory");
    if !names_memory {
        return false;
    }
    let redirect = lower.rfind('>').map(|i| TARGETS.iter().any(|t| lower[i..].contains(t))).unwrap_or(false);
    let tool_write = segments(command).iter().any(|w| match command_of(w) {
        Some((c, a)) => match c {
            "tee" | "jq" | "perl" | "cp" | "mv" => a.iter().any(|x| TARGETS.iter().any(|t| x.to_ascii_lowercase().contains(t))),
            "sed" => a.iter().any(|x| x.starts_with("-i")),
            _ => false,
        },
        None => false,
    });
    redirect || tool_write
}

fn is_mcp_config_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with("settings.json") || p.ends_with("settings.local.json") || p.ends_with(".mcp.json") || p.ends_with("mcp.json") || p.ends_with("config.toml") || p.ends_with(".claude.json") || p.ends_with("mcp_config.json")
}

/// Commands an over-cap session may always run, so it can always close sessions and reach the cluster.
const CAP_EXEMPT: &[&str] = &["ssh", "scp", "kill"];

/// `orca`/`orca-ide` subcommands an over-cap session may run: closing and inspecting, replying to the coordinator. NOT
/// `agent launch`, `terminal create`/`split`, `worktree create` or `orchestration worker-start`, which add sessions.
fn orca_exempt(args: &[String]) -> bool {
    let a = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match a(0) {
        "status" | "list" => true,
        "agent" => matches!(a(1), "close" | "stop" | "status" | "list" | "read" | "show"),
        "terminal" => matches!(a(1), "close" | "stop" | "list" | "read" | "show" | "status"),
        "worktree" => matches!(a(1), "ps" | "list" | "show"),
        "bot" => matches!(a(1), "item" | "work" | "chats") && matches!(a(2), "list" | "show" | ""),
        "orchestration" => match a(1) {
            "check" | "reply" => true,
            // a status/reply send only; a handoff or question send re-opens and wakes a worker
            "send" => args.windows(2).any(|w| w[0] == "--type" && matches!(w[1].as_str(), "status" | "reply")) || args.iter().any(|x| x == "--type=status" || x == "--type=reply"),
            _ => false,
        },
        _ => false,
    }
}

fn cap_exempt(command: &str) -> bool {
    let segs = segments(command);
    !segs.is_empty()
        && segs.iter().all(|w| match command_of(w) {
            Some((c, args)) if matches!(c, "orca" | "orca-ide") => orca_exempt(args),
            Some((c, _)) => CAP_EXEMPT.contains(&c),
            None => false,
        })
}

// ---------------------------------------------------------------------------
// R-P: the placement floor, and R-M: the model-pool floor
// ---------------------------------------------------------------------------

/// The placement policy file carried by this repository: the DOCUMENTATION map (RFC 5737 and RFC 2544 addresses,
/// invented bridges, VLANs and host names). The private policy is read from a host path at run time.
pub const PLACEMENT_POLICY_FILE: &str = "telos-harness/policy/placement.json";
const PLACEMENT_POLICY_JSON: &str = include_str!("../policy/placement.json");
/// The directory (under the config dir and under `/etc`) that holds a host's placement policy.
pub const POLICY_DIR: &str = "telos";
/// The placement policy's file name at a host path.
pub const POLICY_FILE_NAME: &str = "placement-policy.json";
/// The system-wide placement policy, the second path a hook looks in.
pub const SYSTEM_POLICY_PATH: &str = "/etc/telos/placement-policy.json";
/// How a build gets a policy that knows a real cluster: the sentence every closed R-P refusal carries. The deployed
/// route first (a reviewed, signed policy artefact; `docs/harness-policy/deployed-policy.md`), the hand-placed file
/// and the compile-time override as the bootstrap forms.
pub const POLICY_REMEDY: &str = "the deployed route is a `private` instance of the harness policy artefact, reviewed and signed through caretaker and deployed to this host (docs/harness-policy/deployed-policy.md); until then a build of this repository carries the documentation placement policy, which names no real network, and the hook reads a private one from $XDG_CONFIG_HOME/telos/placement-policy.json (or /etc/telos/placement-policy.json), or compiles it by setting TELOS_PLACEMENT_POLICY_JSON (a commit, a review, a rebuild)";
/// The sentence every R-M refusal carries, in the owner's words.
pub const POOL_REMEDY: &str = "use a pool listed allowed in the pools policy (telos-harness/policy/pools.toml)";
/// The policy file, named in every R-M refusal.
pub const POLICY_FILE: &str = "telos-harness/policy/pools.toml";
/// What an exhausted entry with neither `until` nor `reset` is, stated in its refusal and in the delivered rule so a
/// reader never mistakes it for a measured provider quota or expects it to lapse (incident 1).
pub const NO_END_DATE: &str = "The provider's real quota is UNKNOWN to this floor: the hold is the owner's policy statement, not an observed usage limit, it never lapses by clock, and only a reviewed commit to the policy file (an `until`, or a per-model entry) changes it";

/// A network a guest may not be placed on, with the words the owner calls it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForbiddenNet {
    pub label: &'static str,
    pub net: ([u8; 4], u8),
}

/// A segment a Webfold guest may be placed on: the name the `--webfold-segment` marker carries, its VLAN and network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub name: &'static str,
    pub vlan: u16,
    pub net: ([u8; 4], u8),
}

/// Where a placement policy came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicySource {
    /// The documentation map of [`PLACEMENT_POLICY_FILE`], compiled into a public build.
    Documentation,
    /// A private policy, compiled into the owner's build from `TELOS_PLACEMENT_POLICY_JSON`.
    Private,
    /// A private policy in the run-time `TELOS_PLACEMENT_POLICY_JSON` (it wins over the host paths).
    Environment,
    /// A policy read from a file on this host; the path it was read from.
    Host(&'static str),
    /// The deployed, signed policy artefact (`policy_tables`): its content digest, and whether it is the
    /// `documentation` vocabulary (inert on real networks, and CLOSED on a recognised workstation like the
    /// compiled-in map) or a `private` one.
    Deployed {
        digest: &'static str,
        documentation: bool,
    },
    /// Nothing that can judge a placement: R-P refuses every placement and every deployment-tree write.
    Closed(&'static str),
}

/// The placement policy R-P judges against: the networks, bridges, VLAN, segments and guests the owner named. This
/// repository carries only the documentation one; a real cluster is named by a private policy and nowhere else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementData {
    pub source: PolicySource,
    /// Networks a guest may not be placed on.
    pub forbidden: &'static [ForbiddenNet],
    /// Bridges refused by name.
    pub forbidden_bridges: &'static [&'static str],
    /// A bridge carrying this VLAN is refused, and so is `tag=<vlan>`.
    pub forbidden_vlan: u16,
    /// The segments the `--webfold-segment=<name>` marker may name.
    pub segments: &'static [Segment],
    /// Guests the owner named as NOT Webfold's. A placement on one of these ids that carries no hostname is not
    /// refused for want of a hostname; anything else without a hostname is refused by default.
    pub known_non_webfold_vmids: &'static [&'static str],
    /// A hostname starting with one of these is a Webfold guest's.
    pub guest_prefixes: &'static [&'static str],
    /// A hostname containing one of these is a Webfold guest's.
    pub guest_names: &'static [&'static str],
}

/// A handle to a placement policy. `Copy`, so a [`Host`] carries it and [`check_at`] sets it for the R-P functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement(pub &'static PlacementData);

impl Default for Placement {
    /// The documentation map: what a direct call of an R-P function is judged against.
    fn default() -> Self {
        documentation()
    }
}

impl Placement {
    /// Parse a policy. Every string is leaked: a policy is parsed a bounded number of times in a process.
    pub fn parse(json: &'static str, source: PolicySource) -> Result<Placement, String> {
        let v: Value = serde_json::from_str(json)
            .map_err(|e| format!("the placement policy is not JSON: {e}"))?;
        let obj = v
            .as_object()
            .ok_or("the placement policy must be a JSON object")?;
        let text = |e: &Value, key: &str| -> Result<&'static str, String> {
            let s = e
                .get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("`{key}` must be a string"))?;
            Ok(&*Box::leak(s.to_string().into_boxed_str()))
        };
        let list = |key: &str| -> Result<Vec<String>, String> {
            obj.get(key)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("`{key}` must be an array"))?
                .iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| format!("`{key}` must hold strings"))
                })
                .collect()
        };
        let net = |e: &Value| -> Result<([u8; 4], u8), String> {
            let s = e
                .get("net")
                .and_then(Value::as_str)
                .ok_or("a network must be a string `net`")?;
            let (addr, len) = s
                .split_once('/')
                .ok_or("a network is written `a.b.c.d/len`")?;
            let bits = len
                .parse::<u8>()
                .map_err(|_| "a network prefix length must be an integer".to_string())?;
            Ok((
                ipv4(addr).ok_or("a network address must be a dotted quad")?,
                bits,
            ))
        };
        let number = |key: &str| -> Result<u16, String> {
            obj.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| format!("`{key}` must be an integer"))
        };
        fn strings(v: Vec<String>) -> &'static [&'static str] {
            let items: Vec<&'static str> = v
                .into_iter()
                .map(|s| &*Box::leak(s.into_boxed_str()))
                .collect();
            Box::leak(items.into_boxed_slice())
        }
        let forbidden = obj
            .get("forbidden")
            .and_then(Value::as_array)
            .ok_or("`forbidden` must be an array")?
            .iter()
            .map(|e| -> Result<ForbiddenNet, String> {
                Ok(ForbiddenNet {
                    label: text(e, "label")?,
                    net: net(e)?,
                })
            })
            .collect::<Result<Vec<ForbiddenNet>, String>>()?;
        let segments = obj
            .get("segments")
            .and_then(Value::as_array)
            .ok_or("`segments` must be an array")?
            .iter()
            .map(|e| -> Result<Segment, String> {
                let vlan = e
                    .get("vlan")
                    .and_then(Value::as_u64)
                    .and_then(|n| u16::try_from(n).ok())
                    .ok_or("a segment needs an integer `vlan`")?;
                Ok(Segment {
                    name: text(e, "name")?,
                    vlan,
                    net: net(e)?,
                })
            })
            .collect::<Result<Vec<Segment>, String>>()?;
        Ok(Placement(Box::leak(Box::new(PlacementData {
            source,
            forbidden: Box::leak(forbidden.into_boxed_slice()),
            forbidden_bridges: strings(list("forbidden_bridges")?),
            forbidden_vlan: number("forbidden_vlan")?,
            segments: Box::leak(segments.into_boxed_slice()),
            known_non_webfold_vmids: strings(list("known_non_webfold_vmids")?),
            guest_prefixes: strings(list("guest_prefixes")?),
            guest_names: strings(list("guest_names")?),
        }))))
    }

    /// A policy that judges nothing and refuses everything it sees.
    pub fn closed(why: impl Into<String>) -> Placement {
        let why: &'static str = &*Box::leak(why.into().into_boxed_str());
        Placement(Box::leak(Box::new(PlacementData {
            source: PolicySource::Closed(why),
            forbidden: &[],
            forbidden_bridges: &[],
            forbidden_vlan: 0,
            segments: &[],
            known_non_webfold_vmids: &[],
            guest_prefixes: &[],
            guest_names: &[],
        })))
    }

    /// Why this policy judges nothing, when it is closed.
    pub fn closed_why(&self) -> Option<&'static str> {
        match self.0.source {
            PolicySource::Closed(why) => Some(why),
            _ => None,
        }
    }

    /// Is this the same MAP as `other`, whatever each came from? Used to recognise the documentation map when it is
    /// read from a host file rather than compiled in.
    pub fn same_map(&self, other: &Placement) -> bool {
        let (a, b) = (self.0, other.0);
        a.forbidden == b.forbidden
            && a.forbidden_bridges == b.forbidden_bridges
            && a.forbidden_vlan == b.forbidden_vlan
            && a.segments == b.segments
            && a.known_non_webfold_vmids == b.known_non_webfold_vmids
            && a.guest_prefixes == b.guest_prefixes
            && a.guest_names == b.guest_names
    }
}

/// The documentation policy, parsed once. A public build judges by it; so does every direct call of an R-P function.
pub fn documentation() -> Placement {
    static D: std::sync::OnceLock<Placement> = std::sync::OnceLock::new();
    *D.get_or_init(|| {
        Placement::parse(PLACEMENT_POLICY_JSON, PolicySource::Documentation).unwrap_or_else(|why| {
            Placement::closed(format!("{PLACEMENT_POLICY_FILE} does not parse: {why}"))
        })
    })
}

/// The policy compiled into this build: the private one when the build was given `TELOS_PLACEMENT_POLICY_JSON` (the
/// policy as JSON text, read at compile time), else the documentation one. A private policy that does not parse
/// leaves R-P CLOSED rather than judging a map nobody reviewed.
pub fn compiled_placement() -> Placement {
    static P: std::sync::OnceLock<Placement> = std::sync::OnceLock::new();
    *P.get_or_init(|| match option_env!("TELOS_PLACEMENT_POLICY_JSON") {
        Some(json) => Placement::parse(json, PolicySource::Private).unwrap_or_else(|why| {
            Placement::closed(format!(
                "the private placement policy compiled into this build does not parse: {why}"
            ))
        }),
        None => documentation(),
    })
}

/// The documentation map's JSON text, for a test or a tool that needs to place it somewhere.
pub fn documentation_policy_json() -> &'static str {
    PLACEMENT_POLICY_JSON
}

/// The paths a host placement policy is read from, in order: `<config dir>/telos/placement-policy.json`, then
/// `/etc/telos/placement-policy.json`. The config dir is `$XDG_CONFIG_HOME` when it is set and not empty, else
/// `$HOME/.config`; with neither, only the system path is looked in.
pub fn policy_paths(xdg_config_home: Option<&str>, home: Option<&str>) -> Vec<std::path::PathBuf> {
    let nonempty = |v: Option<&str>| v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let config = match nonempty(xdg_config_home) {
        Some(x) => Some(std::path::PathBuf::from(x)),
        None => nonempty(home).map(|h| std::path::Path::new(&h).join(".config")),
    };
    let mut out = Vec::new();
    if let Some(c) = config {
        out.push(c.join(POLICY_DIR).join(POLICY_FILE_NAME));
    }
    out.push(std::path::PathBuf::from(SYSTEM_POLICY_PATH));
    out
}

/// Read a placement policy from the first of `paths` that exists.
///
/// `Ok` is a policy that parses, carrying the path it came from. `Err` is a CLOSED policy: a file that is present but
/// does not parse (or cannot be read) closes the floor, and no file at all closes it too, with every path it looked in
/// named in the reason. It never falls through to a later path once a file was found, and never guesses.
pub fn policy_on_host(paths: &[std::path::PathBuf]) -> Result<Placement, Placement> {
    let looked: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    let all = looked.join(" or ");
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let text: &'static str = Box::leak(text.into_boxed_str());
                let at: &'static str = Box::leak(path.display().to_string().into_boxed_str());
                return Placement::parse(text, PolicySource::Host(at)).map_err(|why| {
                    Placement::closed(format!(
                        "the placement policy at {at} does not parse: {why} (looked in: {all})"
                    ))
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                let at = path.display();
                return Err(Placement::closed(format!(
                    "the placement policy at {at} cannot be read: {e} (looked in: {all})"
                )));
            }
        }
    }
    Err(Placement::closed(format!(
        "no placement policy was found at {all}, and this build carries the documentation placement policy, which names no real network; {POLICY_REMEDY}"
    )))
}

/// The placement policy this machine judges by, from `paths` and the run-time `TELOS_PLACEMENT_POLICY_JSON`:
/// a policy compiled into the build from that variable wins; else the run-time variable, when set, wins over the
/// files; else the first host path that exists. Anything that cannot judge leaves R-P CLOSED.
pub fn live_placement(paths: &[std::path::PathBuf], env_json: Option<&str>) -> Placement {
    let compiled = compiled_placement();
    if compiled.0.source == PolicySource::Private {
        return compiled;
    }
    if let Some(json) = env_json.map(str::trim).filter(|s| !s.is_empty()) {
        let json: &'static str = Box::leak(json.to_string().into_boxed_str());
        return Placement::parse(json, PolicySource::Environment).unwrap_or_else(|why| {
            Placement::closed(format!(
                "the placement policy in TELOS_PLACEMENT_POLICY_JSON does not parse: {why}"
            ))
        });
    }
    match policy_on_host(paths) {
        Ok(p) => p,
        Err(closed) => closed,
    }
}

thread_local! {
    /// The policy the R-P functions on this thread judge against: the one [`check_at`] entered for the current call,
    /// otherwise the documentation map.
    static CURRENT: std::cell::Cell<Option<Placement>> = std::cell::Cell::new(None);
}

/// The placement policy for the R-P functions: the call's [`Host::placement`] inside [`check`], else [`Placement::default`].
pub fn placement() -> Placement {
    CURRENT.with(|c| c.get()).unwrap_or_default()
}

/// Sets [`placement`] for the thread until dropped.
struct Entered(Option<Placement>);

impl Entered {
    fn enter(p: Placement) -> Entered {
        Entered(CURRENT.with(|c| c.replace(Some(p))))
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// The policy the live gate judges by on this machine: the deployed artefact's when one is in force
/// (`policy_tables`), else from the environment and the host paths.
pub fn placement_for(workstation: bool) -> Placement {
    if let Some(p) = policy_tables::tables().placement {
        return placement_for_deployed(workstation, p);
    }
    let env = |k: &str| std::env::var(k).ok();
    let paths = policy_paths(env("XDG_CONFIG_HOME").as_deref(), env("HOME").as_deref());
    let override_json = env("TELOS_PLACEMENT_POLICY_JSON");
    placement_for_dirs(workstation, &paths, override_json.as_deref())
}

/// A deployed placement map on this machine. On a recognised workstation, a deployed `documentation` vocabulary is
/// CLOSED exactly as the compiled-in documentation map is: it names no real network and cannot judge the cluster
/// the hook was installed for; the refusal names the artefact and the change route.
fn placement_for_deployed(workstation: bool, p: Placement) -> Placement {
    match p.0.source {
        PolicySource::Deployed { digest, documentation: true } if workstation => Placement::closed(format!(
            "this telos-hook runs on a recognised workstation and the deployed policy {digest} carries the DOCUMENTATION placement vocabulary, which names no real network and cannot judge the real cluster; deploy a `private` instance of the same schema (a reviewed, signed policy artefact)"
        )),
        _ => p,
    }
}

/// [`placement_for`] with the paths and the override given: what the gate judges by on this machine. On a recognised
/// workstation running the documentation map -- compiled in OR read from a host file -- R-P is CLOSED rather than
/// silently inert on the cluster the hook was installed for, and the reason names the paths.
pub fn placement_for_dirs(workstation: bool, paths: &[std::path::PathBuf], env_json: Option<&str>) -> Placement {
    let p = live_placement(paths, env_json);
    if workstation && p.closed_why().is_none() && p.same_map(&documentation()) {
        let all = paths.iter().map(|x| x.display().to_string()).collect::<Vec<_>>().join(" or ");
        return Placement::closed(format!(
            "this telos-hook runs on a recognised workstation and the placement policy in force is the documentation placement policy, which names no real network and cannot judge the real cluster; place the private policy at {all}"
        ));
    }
    p
}

/// The policy summarised with the R-P rule: the deployed one when in force, else the private one when the build or
/// this host has one that parses, else the documentation map (a closed policy's reason is carried by the refusals
/// themselves).
pub fn delivered_placement() -> Placement {
    // A deployed map that is closed (the documentation vocabulary on a recognised workstation) is delivered as
    // what it is - closed, with its reason - never summarised from the compiled-in map (item 637 review, N1).
    if let Some(p) = policy_tables::tables().placement {
        return p;
    }
    let env = |k: &str| std::env::var(k).ok();
    let paths = policy_paths(env("XDG_CONFIG_HOME").as_deref(), env("HOME").as_deref());
    let override_json = env("TELOS_PLACEMENT_POLICY_JSON");
    let p = live_placement(&paths, override_json.as_deref());
    if p.closed_why().is_some() {
        documentation()
    } else {
        p
    }
}

// ---------------------------------------------------------------------------
// R-C: the remote-build policy (Orca item 495)
// ---------------------------------------------------------------------------

/// The policy file this repository carries as a CANDIDATE: it is never the live one. The owner or Home installs it.
pub const REMOTE_BUILD_POLICY_FILE: &str = "telos-harness/policy/remote-build-policy.json";
/// The directory (under the config dir and under `/etc`) that holds the live remote-build policy.
pub const REMOTE_BUILD_POLICY_DIR: &str = "telos";
/// The remote-build policy's file name at a host path.
pub const REMOTE_BUILD_POLICY_FILE_NAME: &str = "remote-build-policy.json";
/// The system-wide remote-build policy, the second path a hook looks in.
pub const REMOTE_BUILD_SYSTEM_POLICY_PATH: &str = "/etc/telos/remote-build-policy.json";
/// The run-time override: the policy's JSON text. It wins over the host paths, exactly like R-P's override.
pub const REMOTE_BUILD_POLICY_ENV: &str = "TELOS_REMOTE_BUILD_POLICY_JSON";

/// The one sanctioned remote command every R-C build refusal prints.
pub const SANCTIONED_REMOTE_COMMAND: &str = "cargo remote -- <cargo command> [cargo args...]";
/// The environment lookup for the agent socket and the pinned known-hosts file: the real values are never in this
/// public source. The owner's Home config or the owner-placed policy environment supplies them at run time.
pub const AGENT_SOCKET_ENV: &str = "TELOS_REMOTE_SSH_AUTH_SOCK";
pub const KNOWN_HOSTS_ENV: &str = "TELOS_REMOTE_KNOWN_HOSTS";
pub const AGENT_SOCKET_PLACEHOLDER: &str = "<agent-socket>";
pub const KNOWN_HOSTS_PLACEHOLDER: &str = "<fleet-pinned-known-hosts>";

/// The route lines every R-C build refusal prints, with the real ssh values looked up at run time (never compiled in).
pub fn remote_route() -> String {
    let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let socket = env(AGENT_SOCKET_ENV).unwrap_or_else(|| AGENT_SOCKET_PLACEHOLDER.to_string());
    let known_hosts = env(KNOWN_HOSTS_ENV).unwrap_or_else(|| KNOWN_HOSTS_PLACEHOLDER.to_string());
    format!("route: cargo-remote -> lore-submit -> lore-runner on the remote runner (microvm executor), config ~/.config/cargo-remote/cargo-remote.yaml; a JavaScript runner: ssh to another host and run it there; ssh: SSH_AUTH_SOCK={socket} UserKnownHostsFile={known_hosts} StrictHostKeyChecking=yes")
}

/// How R-C treats a local build: advisory (print the route, allow) or strict (print the route, refuse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteBuildMode {
    Advisory,
    Strict,
}

/// Where a remote-build policy came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteBuildSource {
    /// No owner policy: the item 220 default (strict on a recognised workstation).
    Default,
    /// The run-time `TELOS_REMOTE_BUILD_POLICY_JSON` override.
    Environment,
    /// A policy file on this host; the path it was read from.
    Host(&'static str),
    /// The deployed, signed policy artefact (`policy_tables`); its content digest.
    Deployed(&'static str),
}

/// The owner-placed remote-build policy. `owner` and `mode` are both checked when the policy is read: a policy with no
/// owner or an unknown mode is not honoured, and strict can never come from a malformed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteBuildData {
    pub source: RemoteBuildSource,
    pub owner: &'static str,
    pub mode: RemoteBuildMode,
    /// Why this policy is what it is, printed with a build refusal (an ignored file, a bad mode, the item 220 default).
    pub note: &'static str,
    /// Routing hints for the refusal text and the cargo-remote route. They never decide where ssh may go.
    pub remote_builders: &'static [&'static str],
}

/// A handle to a remote-build policy. `Copy`, so a [`Host`] carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteBuild(pub &'static RemoteBuildData);

impl Default for RemoteBuild {
    fn default() -> Self {
        strict_default()
    }
}

impl RemoteBuild {
    pub fn mode(&self) -> RemoteBuildMode {
        self.0.mode
    }

    pub fn is_strict(&self) -> bool {
        self.0.mode == RemoteBuildMode::Strict
    }

    /// Why this policy is what it is (empty when an owner policy parsed cleanly).
    pub fn note(&self) -> &'static str {
        self.0.note
    }

    /// The policy's routing hints (named in the refusal text and the cargo-remote route), not an ssh allowlist.
    pub fn builders(&self) -> &'static [&'static str] {
        self.0.remote_builders
    }

    /// Parse an owner policy. Every string is leaked: a policy is parsed a bounded number of times in a process.
    pub fn parse(json: &'static str, source: RemoteBuildSource) -> Result<RemoteBuild, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("the remote-build policy is not JSON: {e}"))?;
        let obj = v.as_object().ok_or("the remote-build policy must be a JSON object")?;
        if obj.get("policy").and_then(Value::as_str) != Some("remote-build") {
            return Err("`policy` must be \"remote-build\"".to_string());
        }
        let owner = obj
            .get("owner")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("`owner` must be a non-empty string: an owner places this policy")?;
        let mode = match obj.get("mode").and_then(Value::as_str) {
            Some("strict") => RemoteBuildMode::Strict,
            Some("advisory") => RemoteBuildMode::Advisory,
            Some(other) => return Err(format!("`mode` must be advisory or strict, not {other}")),
            None => return Err("`mode` must be a string (advisory or strict)".to_string()),
        };
        let builders: Vec<&'static str> = match obj.get("remote_builders") {
            Some(v) => v
                .as_array()
                .ok_or("`remote_builders` must be an array")?
                .iter()
                .map(|x| {
                    x.as_str()
                        .map(|s| &*Box::leak(s.to_string().into_boxed_str()))
                        .ok_or("`remote_builders` must hold strings")
                })
                .collect::<Result<_, _>>()?,
            None => DEFAULT_REMOTE_BUILDERS.to_vec(),
        };
        Ok(RemoteBuild(Box::leak(Box::new(RemoteBuildData {
            source,
            owner: &*Box::leak(owner.to_string().into_boxed_str()),
            mode,
            note: "",
            remote_builders: Box::leak(builders.into_boxed_slice()),
        }))))
    }
}

/// An explicit owner policy that says advisory.
pub fn advisory() -> RemoteBuild {
    static A: std::sync::OnceLock<RemoteBuild> = std::sync::OnceLock::new();
    *A.get_or_init(|| {
        RemoteBuild(Box::leak(Box::new(RemoteBuildData {
            source: RemoteBuildSource::Default,
            owner: "",
            mode: RemoteBuildMode::Advisory,
            note: "an explicit owner policy says advisory",
            remote_builders: DEFAULT_REMOTE_BUILDERS,
        })))
    })
}

/// The item 220 default: on a recognised owner workstation R-C is STRICT when no owner policy is placed.
pub fn strict_default() -> RemoteBuild {
    strict_with_note(RemoteBuildSource::Default, "no owner remote-build policy is placed, so the recognised-workstation default (item 220) is strict")
}

/// A strict policy with a printed reason (an ignored or malformed file fails closed to strict).
pub fn strict_with_note(source: RemoteBuildSource, note: impl Into<String>) -> RemoteBuild {
    RemoteBuild(Box::leak(Box::new(RemoteBuildData {
        source,
        owner: "",
        mode: RemoteBuildMode::Strict,
        note: &*Box::leak(note.into().into_boxed_str()),
        remote_builders: DEFAULT_REMOTE_BUILDERS,
    })))
}

/// The record of a deployed policy artefact: `mode` as the artefact carries it (an `advisory` is honoured here,
/// because the signature is the authority the owner-placed file's ownership check stands in for), the owner the
/// artefact names (empty when it names none: the documentation instance), and the routing hints. Every string is
/// leaked: a record is built once per process.
pub fn remote_build_deployed(
    mode: RemoteBuildMode,
    owner: &str,
    builders: &[&str],
    digest: &str,
) -> RemoteBuild {
    let digest: &'static str = Box::leak(digest.to_string().into_boxed_str());
    let builders: Vec<&'static str> = builders
        .iter()
        .map(|b| &*Box::leak(b.to_string().into_boxed_str()))
        .collect();
    RemoteBuild(Box::leak(Box::new(RemoteBuildData {
        source: RemoteBuildSource::Deployed(digest),
        owner: Box::leak(owner.to_string().into_boxed_str()),
        mode,
        note: "",
        remote_builders: Box::leak(builders.into_boxed_slice()),
    })))
}

/// The paths a host remote-build policy is read from, in order: `<config dir>/telos/remote-build-policy.json`, then
/// `/etc/telos/remote-build-policy.json` (the same resolution as R-P's placement policy).
pub fn remote_build_policy_paths(xdg_config_home: Option<&str>, home: Option<&str>) -> Vec<std::path::PathBuf> {
    let nonempty = |v: Option<&str>| v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let config = match nonempty(xdg_config_home) {
        Some(x) => Some(std::path::PathBuf::from(x)),
        None => nonempty(home).map(|h| std::path::Path::new(&h).join(".config")),
    };
    let mut out = Vec::new();
    if let Some(c) = config {
        out.push(c.join(REMOTE_BUILD_POLICY_DIR).join(REMOTE_BUILD_POLICY_FILE_NAME));
    }
    out.push(std::path::PathBuf::from(REMOTE_BUILD_SYSTEM_POLICY_PATH));
    out
}

/// The effective uid of this process, from /proc (std has no euid); `0` when it cannot be read, which only accepts a
/// root-owned policy.
pub fn current_uid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("Uid:")
                    .and_then(|v| v.split_whitespace().nth(1))
                    .and_then(|v| v.parse().ok())
            })
        })
        .unwrap_or(0)
}

/// Is a policy file safe to read? The caller has already rejected a symlink; it must be owned by root or by the
/// running user, and must not be group- or world-writable. `euid` is a parameter so the ownership rule is testable
/// without root.
pub fn policy_file_check(md: &std::fs::Metadata, euid: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let uid = md.uid();
    if uid != 0 && uid != euid {
        return Err(format!("it is owned by uid {uid}, not by root or by the running user (uid {euid})"));
    }
    if md.mode() & 0o022 != 0 {
        return Err(format!("it is group- or world-writable (mode {:o})", md.mode() & 0o777));
    }
    Ok(())
}

/// May the policy at `path` select ADVISORY? Only a root-owned, non-symlink, not group/world-writable file under
/// `/etc/telos`: a policy in XDG or any user-owned path can only STRENGTHEN (select strict), never weaken.
pub fn may_select_advisory(path: &std::path::Path, md: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let system = std::path::Path::new(REMOTE_BUILD_SYSTEM_POLICY_PATH);
    let etc = system.parent().unwrap_or(std::path::Path::new("/etc/telos"));
    path.starts_with(etc) && md.uid() == 0 && md.mode() & 0o022 == 0 && !md.file_type().is_symlink()
}

/// Read a remote-build policy from the host paths. ADVISORY may be selected only by a root-owned regular file under
/// `/etc/telos`; every other path can only strengthen. A file that is a symlink, unsafe, unreadable or does not parse
/// is IGNORED and the policy fails closed to STRICT with a printed reason (never to allow). No file at all is the item
/// 220 default: strict on a recognised workstation.
pub fn remote_build_on_host(paths: &[std::path::PathBuf]) -> RemoteBuild {
    let euid = current_uid();
    let mut hard: Option<String> = None;
    let mut advisory_ok = false;
    for path in paths {
        let at = path.display().to_string();
        let md = match std::fs::symlink_metadata(path) {
            Ok(md) => md,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                hard.get_or_insert(format!("the remote-build policy at {at} cannot be read: {e}; strict is kept"));
                continue;
            }
        };
        if md.file_type().is_symlink() {
            hard.get_or_insert(format!("the remote-build policy at {at} is a symlink; a policy is a plain file, so it is ignored and strict is kept"));
            continue;
        }
        // Resolve the real path and re-check THAT, so a symlinked parent cannot smuggle a different file in.
        let real = match path.canonicalize() {
            Ok(r) => r,
            Err(e) => {
                hard.get_or_insert(format!("the remote-build policy at {at} cannot be resolved: {e}; strict is kept"));
                continue;
            }
        };
        let rmd = match std::fs::symlink_metadata(&real) {
            Ok(m) => m,
            Err(e) => {
                hard.get_or_insert(format!("the remote-build policy at {at} cannot be read: {e}; strict is kept"));
                continue;
            }
        };
        if rmd.file_type().is_symlink() {
            hard.get_or_insert(format!("the remote-build policy at {at} resolves to a symlink; it is ignored and strict is kept"));
            continue;
        }
        if let Err(why) = policy_file_check(&rmd, euid) {
            hard.get_or_insert(format!("the remote-build policy at {at} is ignored: {why}; strict is kept"));
            continue;
        }
        let text: &'static str = match std::fs::read_to_string(&real) {
            Ok(t) => Box::leak(t.into_boxed_str()),
            Err(e) => {
                hard.get_or_insert(format!("the remote-build policy at {at} cannot be read: {e}; strict is kept"));
                continue;
            }
        };
        let at: &'static str = Box::leak(at.into_boxed_str());
        match RemoteBuild::parse(text, RemoteBuildSource::Host(at)) {
            Err(why) => {
                hard.get_or_insert(format!("the remote-build policy at {at} does not parse: {why}; strict is kept"));
            }
            Ok(p) if p.is_strict() => return p,
            Ok(_) => {
                if may_select_advisory(&real, &rmd) {
                    advisory_ok = true;
                }
                // a user-owned path (or the environment) can only strengthen: its advisory is ignored
            }
        }
    }
    if let Some(why) = hard {
        return strict_with_note(RemoteBuildSource::Default, why);
    }
    if advisory_ok {
        return advisory();
    }
    strict_default()
}

/// The remote-build policy in force: the environment override may only STRENGTHEN (strict); an advisory override is
/// ignored. Anything that does not parse is strict. The host paths follow (see [`remote_build_on_host`]).
pub fn live_remote_build(paths: &[std::path::PathBuf], env_json: Option<&str>) -> RemoteBuild {
    if let Some(json) = env_json.map(str::trim).filter(|s| !s.is_empty()) {
        let json: &'static str = Box::leak(json.to_string().into_boxed_str());
        match RemoteBuild::parse(json, RemoteBuildSource::Environment) {
            Ok(p) if p.is_strict() => return p,
            Ok(_) => {} // never to advisory: fall through to the owner's files
            Err(why) => {
                return strict_with_note(
                    RemoteBuildSource::Environment,
                    format!("the remote-build policy in {REMOTE_BUILD_POLICY_ENV} does not parse: {why}; strict is kept"),
                )
            }
        }
    }
    remote_build_on_host(paths)
}

/// The remote-build policy on this machine: the deployed artefact's record when one is in force (`policy_tables`;
/// its `advisory` is honoured because a signature, not a file's owner, is its authority), else from the
/// environment and the host paths.
pub fn remote_build_for() -> RemoteBuild {
    if let Some(r) = policy_tables::tables().remote_build {
        return r;
    }
    let env = |k: &str| std::env::var(k).ok();
    let paths = remote_build_policy_paths(env("XDG_CONFIG_HOME").as_deref(), env("HOME").as_deref());
    live_remote_build(&paths, env(REMOTE_BUILD_POLICY_ENV).as_deref())
}

/// Is this path the live remote-build policy? A write to it is refused: the owner or SRE places it, never an agent
/// and never a hook.
pub fn is_remote_build_policy_path(path: &str) -> bool {
    let p = std::path::Path::new(path);
    p.file_name().map(|n| n == REMOTE_BUILD_POLICY_FILE_NAME).unwrap_or(false)
        && p.parent().and_then(|d| d.file_name()).map(|d| d == REMOTE_BUILD_POLICY_DIR).unwrap_or(false)
}

/// Does this command text name the remote-build policy anywhere? Used for the write-target check, whatever the tool.
pub fn names_remote_build_policy(text: &str) -> bool {
    text.contains(REMOTE_BUILD_POLICY_FILE_NAME)
}

/// Is the first command of this line a read-only tool? A read of the policy stays allowed; anything else naming it is
/// a possible write and is refused (fail closed, whatever the tool: python, perl, install, ...).
fn read_only_policy_command(command: &str) -> bool {
    let first = command
        .trim_start()
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&'))
        .next()
        .unwrap_or("");
    matches!(
        first,
        "cat" | "grep" | "rg" | "less" | "more" | "head" | "tail" | "stat" | "ls" | "sha256sum" | "file" | "wc" | "strings" | "git" | "diff" | "cmp"
    )
}

/// Is this command the sanctioned remote route (or the ssh/builder route), which R-C always allows?
pub fn is_sanctioned_remote(cmd: &str, args: &[String]) -> bool {
    (cmd == "cargo" && args.first().map(String::as_str) == Some("remote"))
        || matches!(cmd, "cargo-remote" | "lore-submit" | "lore-runner")
}

/// A local command the remote route covers: a Rust, Nix, container or JavaScript build. A package install, a clone and
/// a download are not builds and are not covered.
pub fn remote_route_applies(cmd: &str, args: &[String]) -> bool {
    if is_sanctioned_remote(cmd, args) {
        return false;
    }
    if js_refusal(cmd, args) {
        return !(matches!(cmd, "npm" | "pnpm" | "yarn" | "bun") && has_arg(args, &["install", "i", "add", "ci"]));
    }
    match cmd {
        "cargo" | "rustc" | "rustup" | "nix" | "nix-build" | "nix-shell" | "nix-env" | "docker" | "podman" | "docker-compose" => true,
        n if n.starts_with("cargo-") => true,
        _ => false,
    }
}

/// The default routing hints when the policy names none: NONE. They decide nothing about ssh, so this public source
/// never carries a fleet host name.
pub const DEFAULT_REMOTE_BUILDERS: &[&str] = &[];

/// Options of ssh that take a separate value, so the next word is not the host.
const SSH_VALUE_OPTS: &[&str] = &["-B", "-b", "-c", "-D", "-E", "-e", "-F", "-I", "-i", "-J", "-L", "-l", "-m", "-O", "-o", "-p", "-Q", "-R", "-S", "-W", "-w"];

/// The host-like values inside one ssh `-o` option: `Hostname=`, `ProxyJump=` and the host of a `ProxyCommand=`.
fn ssh_option_hosts(opt: &str) -> Vec<String> {
    let lower = opt.to_ascii_lowercase();
    let mut out = Vec::new();
    for key in ["hostname=", "proxyjump="] {
        if let Some(i) = lower.find(key) {
            if let Some(h) = opt[i + key.len()..].split_whitespace().next().and_then(|v| v.split(',').next()) {
                out.push(h.to_string());
            }
        }
    }
    if lower.contains("proxycommand") {
        // `ProxyCommand=ssh -W %h:%p localhost`: the last plain word is the host.
        if let Some(h) = opt
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| c == '\'' || c == '"'))
            .filter(|w| !w.is_empty() && !w.starts_with('-') && !w.contains('%') && !w.contains('='))
            .filter(|w| !matches!(*w, "ssh" | "nc" | "connect" | "exec"))
            .last()
        {
            out.push(h.to_string());
        }
    }
    out
}

/// The hosts an ssh command line reaches: the first non-option operand, every `-J` jump host, and the hosts inside
/// `-o Hostname=`, `-o ProxyJump=` and `-o ProxyCommand=`.
pub fn ssh_targets(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            if let Some(h) = args.get(i + 1) {
                out.push(h.clone());
            }
            break;
        }
        if a == "-J" || a == "-o" {
            if let Some(v) = args.get(i + 1) {
                if a == "-J" {
                    out.extend(v.split(',').map(str::to_string));
                } else {
                    out.extend(ssh_option_hosts(v));
                }
            }
            i += 2;
            continue;
        }
        if let Some(v) = a.strip_prefix("-J").filter(|v| !v.is_empty()) {
            out.extend(v.split(',').map(str::to_string));
            i += 1;
            continue;
        }
        if let Some(v) = a.strip_prefix("-o").filter(|v| !v.is_empty()) {
            out.extend(ssh_option_hosts(v));
            i += 1;
            continue;
        }
        if SSH_VALUE_OPTS.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        out.push(a.clone());
        break;
    }
    out
}

/// The hosts scp/rsync copy to or from: `[user@]host:path`, `ssh://[user@]host/path`, `rsync://host/path`.
pub fn copy_targets(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        if a.starts_with('-') {
            continue;
        }
        if let Some(rest) = a.strip_prefix("rsync://") {
            out.push(rest.split('/').next().unwrap_or("").to_string());
            continue;
        }
        if let Some(rest) = a.strip_prefix("ssh://") {
            out.push(rest.split('/').next().unwrap_or("").to_string());
            continue;
        }
        // Brackets first: `[::1]:/tmp` and `user@[::1]:/tmp` are one host, not a split at the first colon.
        let after_user = a.rsplit('@').next().unwrap_or(a);
        let host = if let Some(rest) = after_user.strip_prefix('[') {
            rest.split(']').next().unwrap_or(rest)
        } else {
            match after_user.split_once(':') {
                Some((h, _)) if !h.is_empty() && !h.contains('/') => h,
                _ => continue,
            }
        };
        if !host.is_empty() {
            out.push(host.to_string());
        }
    }
    out
}

/// The bare host name of an operand: `user@host`, `[::1]:22`, `host:22` -> the host, lowercased.
fn host_name(h: &str) -> String {
    let h = h.trim().rsplit('@').next().unwrap_or(h);
    let h = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else if h.matches(':').count() == 1 && h.rsplit(':').next().map(|p| p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) {
        h.split(':').next().unwrap_or(h)
    } else {
        h
    };
    h.trim_matches(['[', ']']).to_ascii_lowercase()
}

/// This machine's hostname, lowercased.
pub fn own_hostname() -> String {
    std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_ascii_lowercase()
}

/// This machine's own addresses: its hostname's resolution plus every local interface address the kernel lists
/// (IPv4 from /proc/net/fib_trie, IPv6 from /proc/net/if_inet6), so an ssh to a LAN address is recognised as this
/// machine even when /etc/hosts maps the hostname to a loopback address only.
pub fn own_addresses(hostname: &str) -> Vec<std::net::IpAddr> {
    use std::net::ToSocketAddrs;
    let mut out: Vec<std::net::IpAddr> = (hostname, 0u16).to_socket_addrs().map(|it| it.map(|s| s.ip()).collect()).unwrap_or_default();
    out.extend(local_interface_addresses());
    out
}

/// Every address assigned to a local interface, read from procfs (no external command, no new dependency).
pub fn local_interface_addresses() -> Vec<std::net::IpAddr> {
    let mut out = Vec::new();
    if let Ok(trie) = std::fs::read_to_string("/proc/net/fib_trie") {
        out.extend(parse_fib_trie(&trie));
    }
    if let Ok(v6) = std::fs::read_to_string("/proc/net/if_inet6") {
        out.extend(parse_if_inet6(&v6));
    }
    out
}

/// IPv4 addresses the kernel marks `/32 host LOCAL` (or another host LOCAL prefix) in /proc/net/fib_trie: the address
/// is the `|-- a.b.c.d` line above the marker.
pub fn parse_fib_trie(text: &str) -> Vec<std::net::IpAddr> {
    let mut out = Vec::new();
    let mut last: Option<std::net::IpAddr> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("|-- ").or_else(|| t.strip_prefix("+-- ")) {
            last = rest.split_whitespace().next().and_then(|w| w.parse().ok());
        } else if t.contains("host LOCAL") {
            if let Some(ip) = last.take() {
                out.push(ip);
            }
        }
    }
    out
}

/// IPv6 addresses in /proc/net/if_inet6 (`<32 hex chars> <ifindex> <prefix> <scope> <flags> <dev>`).
pub fn parse_if_inet6(text: &str) -> Vec<std::net::IpAddr> {
    text.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|h| h.len() == 32 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .filter_map(|h| {
            let groups: Vec<&str> = (0..8).map(|i| &h[i * 4..i * 4 + 4]).collect();
            groups.join(":").parse().ok()
        })
        .collect()
}

/// Is `host` this machine (localhost, a loopback address, the own hostname or one of its addresses)?
pub fn is_local_host(host: &str, own_hostname: &str, own: &[std::net::IpAddr]) -> bool {
    use std::net::ToSocketAddrs;
    let h = host_name(host);
    if h.is_empty() {
        return false;
    }
    if h == "localhost" || h.ends_with(".localhost") || h == own_hostname {
        return true;
    }
    (h.as_str(), 0u16)
        .to_socket_addrs()
        .map(|mut it| it.any(|a| a.ip().is_loopback() || own.contains(&a.ip())))
        .unwrap_or(false)
}

/// R-C over ssh/scp/rsync: NOT gated by destination - connecting to another host never builds here. Only a target
/// that is THIS machine is refused, because that would run the command (and any build in it) locally. `builders` is
/// passed only as routing hints for the message; it decides nothing. The own hostname and addresses are parameters
/// so the rule is testable.
pub fn self_target_refusal(cmd: &str, args: &[String], builders: &[&str], own_hostname: &str, own: &[std::net::IpAddr]) -> Option<String> {
    let targets = match cmd {
        "ssh" => ssh_targets(args),
        "scp" | "rsync" => copy_targets(args),
        _ => return None,
    };
    for raw in targets {
        let h = host_name(&raw);
        if h.is_empty() {
            continue;
        }
        if is_local_host(&h, own_hostname, own) {
            let hints = if builders.is_empty() {
                String::new()
            } else {
                format!(" The owner policy's routing hints (they do not decide where ssh may go): {}.", builders.join(", "))
            };
            return Some(format!(
                "`{cmd}` to `{h}` is a LOCAL connection: this machine is the workstation, so the command (and any build it runs) would run here. For a build use {SANCTIONED_REMOTE_COMMAND}, or ssh to another host.{hints}"
            ));
        }
    }
    None
}

/// The one message every R-C build refusal carries: the sanctioned command and the route.
pub fn remote_route_message(name: &str) -> String {
    format!(
        "`{name}` is not run on the workstation: use the sanctioned remote route. Run: {SANCTIONED_REMOTE_COMMAND}. {}. Never a local build.",
        remote_route()
    )
}

// Advisory mode prints the route and ALLOWS; the advisories are collected per call and read by the hook.
thread_local! {
    static ADVISORIES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn advise(message: String) {
    ADVISORIES.with(|a| a.borrow_mut().push(message));
}

fn clear_advisories() {
    ADVISORIES.with(|a| a.borrow_mut().clear());
}

/// The advisory messages of the last [`check`] on this thread (empty in strict mode).
pub fn advisories() -> Vec<String> {
    ADVISORIES.with(|a| a.borrow().clone())
}

/// The phrases that make a brief a BUILD task, and the markers that carry the remote route.
const BUILD_TASK_PHRASES: &[&str] = &[
    "cargo build", "cargo test", "cargo check", "cargo clippy", "cargo run", "cargo nextest", "cargo bench", "rustc ", "nix build", "nix-shell", "docker build",
    "npm run build", "npm test", "npm run test", "bun test", "bun run", "pnpm test", "pnpm run", "yarn build", "yarn test", "cargo-slot",
];
const REMOTE_MARKERS: &[&str] = &["cargo remote", "cargo-remote", "lore-submit", "lore-runner", "box-run", "ssh ", "pct exec"];

/// R-C over a worker spec or a launcher brief: a build task must carry the remote route. A spec that asks for a build
/// and names no route sends a worker to build on the workstation.
pub fn remote_brief_refusal(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let build = BUILD_TASK_PHRASES.iter().find(|p| lower.contains(**p))?;
    if REMOTE_MARKERS.iter().any(|m| lower.contains(m)) {
        return None;
    }
    Some(format!(
        "this is a build task (`{build}`) but it carries no remote route: a worker spec or launcher call that asks for a build must say {SANCTIONED_REMOTE_COMMAND}. {}.", remote_route()
    ))
}

/// R-C over a COMMAND LINE: a brief passed inline to a launcher that asks for a build without the remote route.
pub fn remote_launch_refusal(command: &str) -> Option<String> {
    for (words, _) in split_segments(command) {
        let mut i = 0;
        while i < words.len() {
            let w = &words[i];
            let (flag, inline) = match w.split_once('=') {
                Some((f, v)) => (f.to_ascii_lowercase(), Some(v.to_string())),
                None => (w.to_ascii_lowercase(), None),
            };
            if BRIEF_FLAGS.contains(&flag.as_str()) {
                if let Some(value) = inline.or_else(|| words.get(i + 1).cloned()) {
                    if let Some(m) = remote_brief_refusal(&value) {
                        return Some(format!("{m} (the brief passed inline as `{flag}`)"));
                    }
                }
            }
            i += 1;
        }
    }
    None
}

/// A path that carries a worker spec or a launcher brief (the file forms the launcher check reads).
pub fn is_brief_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    ["brief", "spec", "worker", "dispatch", "task", "launch"].iter().any(|w| lower.contains(w))
}

/// Providers the owner banned absolutely; the policy file cannot un-ban them. The compiled-in bootstrap table
/// (`policy_tables`); a deployed artefact's `model_pools.absolute_bans` replaces it for the process.
pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];

/// The versioned pool policy, compiled in: the bootstrap table the floor reads when no policy is deployed
/// (`policy_tables`). A deployed artefact's `[model_pools]` replaces it for the process, which is what makes a
/// pool's state a reviewed, signed change instead of a rebuild.
pub const POOLS_POLICY: &str = include_str!("../policy/pools.toml");

/// Unix seconds now. Every time-dependent rule takes the clock as an argument so a test can pin it.
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `a.b.c.d` as octets.
pub fn ipv4(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut n = 0;
    for part in s.split('.') {
        if n == 4 || part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out[n] = part.parse().ok()?;
        n += 1;
    }
    (n == 4).then_some(out)
}

/// Is `ip` inside `net/prefix`?
pub fn in_net(ip: [u8; 4], net: ([u8; 4], u8)) -> bool {
    let bits = net.1 as u32;
    let mask: u32 = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
    (u32::from_be_bytes(ip) & mask) == (u32::from_be_bytes(net.0) & mask)
}

/// Every dotted-quad literal in `text`, boundary aware (`192.0.2.5/24` yields `192.0.2.5`; `1.2.3.4.5` yields nothing).
pub fn ipv4_literals(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i;
        let mut dots = 0;
        while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
            if b[j] == b'.' {
                dots += 1;
            }
            j += 1;
        }
        if dots == 3 {
            let cand = &text[start..j];
            let before_ok = start == 0 || !(b[start - 1].is_ascii_digit() || b[start - 1] == b'.');
            let after_ok = j == b.len() || !(b[j].is_ascii_digit() || b[j] == b'.');
            if before_ok && after_ok && ipv4(cand).is_some() {
                out.push(cand.to_string());
            }
        }
        i = if j > i { j } else { i + 1 };
    }
    out
}

/// The literals in `text` that lie in a forbidden network of the policy.
pub fn forbidden_addresses(text: &str) -> Vec<String> {
    let p = placement();
    ipv4_literals(text)
        .into_iter()
        .filter(|l| ipv4(l).map(|ip| in_forbidden_net(&ip, &p)).unwrap_or(false))
        .collect()
}

/// Is `ip` inside one of the policy's forbidden networks?
fn in_forbidden_net(ip: &[u8; 4], p: &Placement) -> bool {
    p.0.forbidden.iter().any(|n| in_net(*ip, n.net))
}

/// Does a bridge name carry this VLAN? `vmbr362`, `vlan362`, `br362`, `vmbr9.362` all do; `vmbr8362` does not.
pub fn bridge_carries_vlan(name: &str, vlan: u16) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let v = vlan.to_string();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|t| t == v || t == format!("vlan{v}") || t == format!("vmbr{v}") || t == format!("br{v}"))
}

/// Is this bridge forbidden outright (one the policy names) or does it carry the policy's forbidden VLAN?
pub fn bridge_forbidden(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    let p = placement();
    p.0.forbidden_bridges.iter().any(|b| *b == n.as_str())
        || bridge_carries_vlan(&n, p.0.forbidden_vlan)
}

/// One `--net<N>` operand, parsed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetOperand {
    pub raw: String,
    pub bridge: Option<String>,
    pub ip: Option<String>,
    pub gw: Option<String>,
    pub tag: Option<u16>,
}

fn parse_net_operand(raw: &str) -> NetOperand {
    let mut op = NetOperand { raw: raw.to_string(), ..NetOperand::default() };
    for part in raw.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else { continue };
        let v = v.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
        match k.trim().to_ascii_lowercase().as_str() {
            "bridge" => op.bridge = Some(v),
            "ip" => op.ip = Some(v),
            "gw" => op.gw = Some(v),
            "tag" => op.tag = v.parse().ok(),
            _ => {}
        }
    }
    op
}

/// Every `--net<N>` operand in the text, with its value (`--net0 bridge=vmbr9`, `--net0=virtio,bridge=vmbr9`).
pub fn net_operands(text: &str) -> Vec<NetOperand> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= b.len() {
        if &b[i..i + 5] == b"--net" {
            let mut j = i + 5;
            let ds = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > ds {
                let mut k = j;
                if b.get(k) == Some(&b'=') {
                    k += 1;
                } else {
                    while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                        k += 1;
                    }
                }
                let start = k;
                while k < b.len() && !b[k].is_ascii_whitespace() {
                    k += 1;
                }
                let raw = String::from_utf8_lossy(&b[start..k]).trim_matches(|c| c == '\'' || c == '"').to_string();
                out.push(parse_net_operand(&raw));
                i = k;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// What makes this operand forbidden, if anything.
pub fn operand_forbidden(op: &NetOperand) -> Option<String> {
    let p = placement();
    if let Some(b) = &op.bridge {
        if bridge_forbidden(b) {
            return Some(format!("bridge={b}"));
        }
    }
    if op.tag == Some(p.0.forbidden_vlan) {
        return Some(format!("tag={}", p.0.forbidden_vlan));
    }
    for (k, v) in [("ip", &op.ip), ("gw", &op.gw)] {
        if let Some(v) = v {
            if let Some(lit) = ipv4_literals(v)
                .into_iter()
                .find(|l| ipv4(l).map(|ip| in_forbidden_net(&ip, &p)).unwrap_or(false))
            {
                return Some(format!("{k}={lit}"));
            }
        }
    }
    None
}

/// Is every bridge, address and tag of this operand inside the named allowed segment? An operand that names neither a
/// bridge nor an address cannot be shown to be inside it, so it is not.
pub fn operand_in_segment(op: &NetOperand, vlan: u16, net: ([u8; 4], u8)) -> bool {
    if op.bridge.is_none() && op.ip.is_none() && op.gw.is_none() {
        return false;
    }
    if let Some(b) = &op.bridge {
        if bridge_forbidden(b) || !bridge_carries_vlan(b, vlan) {
            return false;
        }
    }
    if let Some(t) = op.tag {
        if t != vlan {
            return false;
        }
    }
    for v in [&op.ip, &op.gw].into_iter().flatten() {
        let lits = ipv4_literals(v);
        if lits.is_empty() || !lits.iter().all(|l| ipv4(l).map(|ip| in_net(ip, net)).unwrap_or(false)) {
            return false;
        }
    }
    true
}

/// Words of a command with the quotes removed: a quoted string becomes its own words, so the remote command inside
/// `ssh host 'pct set 8123 --hostname doc-two --net0 bridge=vmbr9'` is read. This is a classifier, not a shell: a
/// quoted argument that merely LOOKS like a placement is judged the same way the CT/VM limit rule judges a quoted
/// remote command.
pub fn loose_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        match c {
            '\'' | '"' => {}
            c if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '{' | '}') => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Is this a guest-placement command form? `pct set|create|restore|clone|move`, `qm set|create|clone`,
/// `pvesh create .../lxc|qemu`.
pub fn placement_form(words: &[String]) -> bool {
    for (i, w) in words.iter().enumerate() {
        match base(w) {
            "pct" | "qm" => {
                if words.get(i + 1).is_some_and(|sub| matches!(sub.as_str(), "set" | "create" | "restore" | "clone" | "move")) {
                    return true;
                }
            }
            "pvesh" if words.get(i + 1).map(String::as_str) == Some("create") && words[i..].iter().any(|t| t.contains("/lxc") || t.contains("/qemu")) => return true,
            _ => {}
        }
    }
    false
}

/// The hostname a placement names, lowercased.
pub fn hostname_on_line(words: &[String]) -> Option<String> {
    for (i, w) in words.iter().enumerate() {
        let l = w.to_ascii_lowercase();
        if let Some(v) = l.strip_prefix("--hostname=").or_else(|| l.strip_prefix("hostname=")) {
            return Some(v.to_string());
        }
        if l == "--hostname" {
            if let Some(v) = words.get(i + 1) {
                return Some(v.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Is this hostname a Webfold guest's? The policy decides: a prefix it lists, or a name it lists contained in it.
pub fn webfold_guest(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() {
        return false;
    }
    let p = placement();
    p.0.guest_prefixes.iter().any(|x| n.starts_with(x))
        || p.0.guest_names.iter().any(|x| n.contains(x))
}

/// The guest id of a `pct|qm <sub> <vmid>` form.
pub fn vmid_on_line(words: &[String]) -> Option<String> {
    for (i, w) in words.iter().enumerate() {
        if matches!(base(w), "pct" | "qm") {
            if let Some(v) = words.get(i + 2) {
                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                    return Some(v.clone());
                }
            }
        }
    }
    None
}

/// Whose guest is this placement for?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Webfold,
    NonWebfold,
    Unknown,
}

/// The explicit segment marker: `--webfold-segment=<name>` (or the space form), where `<name>` is a segment of the
/// policy. Anything else is `invalid`.
pub fn segment_marker(words: &[String]) -> Option<&'static str> {
    for (i, w) in words.iter().enumerate() {
        let l = w.to_ascii_lowercase();
        let v = l.strip_prefix("--webfold-segment=").map(str::to_string).or_else(|| {
            (l == "--webfold-segment").then(|| words.get(i + 1).map(|x| x.to_ascii_lowercase()).unwrap_or_default())
        });
        if let Some(v) = v {
            return Some(
                placement()
                    .0
                    .segments
                    .iter()
                    .find(|s| s.name == v)
                    .map(|s| s.name)
                    .unwrap_or("invalid"),
            );
        }
    }
    None
}

/// R-P part 1: a guest placement onto a forbidden segment. `None` = allowed.
pub fn placement_refusal(text: &str) -> Option<String> {
    let words = loose_words(text);
    let ops = net_operands(text);
    if ops.is_empty() {
        return None; // no network placement in this command
    }
    let p = placement();
    let form = placement_form(&words);
    let shape = if form {
        "this command places a guest"
    } else {
        "this command carries a --net operand"
    };
    if let Some(why) = p.closed_why() {
        // nothing can be judged without a policy: fail closed, and say why
        return Some(format!("{shape} but {why}, so the placement cannot be judged: REFUSED BY DEFAULT (fail closed). {POLICY_REMEDY}."));
    }
    let target = match hostname_on_line(&words) {
        Some(h) if webfold_guest(&h) => Target::Webfold,
        Some(_) => Target::NonWebfold,
        None => match vmid_on_line(&words) {
            Some(v) if p.0.known_non_webfold_vmids.contains(&v.as_str()) => Target::NonWebfold,
            _ => Target::Unknown,
        },
    };
    if target == Target::NonWebfold {
        return None;
    }
    let marker = segment_marker(&words);
    let what = ops.iter().find_map(operand_forbidden);
    let remedy = placement_remedy(&p);
    let names: Vec<&str> = p.0.segments.iter().map(|s| s.name).collect();
    if target == Target::Unknown && marker.is_none() {
        return Some(format!(
            "{shape} but names no hostname, so the floor cannot tell whether it is a Webfold guest: REFUSED BY DEFAULT. Add --hostname <name>, or the explicit marker --webfold-segment={} when every bridge and address on the line is inside that segment. {remedy}.",
            names.join("|")
        ));
    }
    if let Some(what) = what {
        return Some(format!(
            "{shape} on a forbidden segment ({what}). {remedy}."
        ));
    }
    match marker {
        Some(name) if p.0.segments.iter().any(|s| s.name == name) => {
            let seg =
                p.0.segments
                    .iter()
                    .find(|s| s.name == name)
                    .expect("a segment the marker names");
            let outside = ops
                .iter()
                .find(|op| !operand_in_segment(op, seg.vlan, seg.net));
            outside.map(|op| {
                format!(
                    "the marker --webfold-segment={name} is only honoured when every bridge and address on the line is inside {name} (VLAN {} bridges, {}), and `{}` is not. {remedy}.",
                    seg.vlan,
                    net_text(seg.net),
                    op.raw
                )
            })
        }
        Some(_) => Some(format!(
            "--webfold-segment must be {}. {remedy}.",
            names.join(" or ")
        )),
        None => None,
    }
}

/// The sentence every R-P refusal carries: where Webfold guests go and which networks are forbidden, in the policy's
/// words.
pub fn placement_remedy(p: &Placement) -> String {
    // the owner's sentence shape: `VLAN <n> (staging) or <m> (production)` - the word once, before the first VLAN
    let segments: Vec<String> =
        p.0.segments
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i == 0 {
                    format!("VLAN {} ({})", s.vlan, s.name)
                } else {
                    format!("{} ({})", s.vlan, s.name)
                }
            })
            .collect();
    let forbidden: Vec<String> =
        p.0.forbidden
            .iter()
            .map(|n| {
                format!("{} {}", n.label, net_text(n.net))
                    .trim()
                    .to_string()
            })
            .collect();
    let mut out = format!(
        "place Webfold guests on {}",
        if segments.is_empty() {
            "a segment the placement policy names".to_string()
        } else {
            segments.join(" or ")
        }
    );
    if !forbidden.is_empty() {
        out.push_str(&format!("; {} are forbidden", forbidden.join(" and ")));
    }
    out
}

/// One line naming what a policy judges: delivered with the R-P rule, so an agent on the owner's workstation reads the
/// real segments there, and nowhere else (the public source carries only the documentation map).
pub fn placement_summary(p: &Placement) -> String {
    if let Some(why) = p.closed_why() {
        return format!("CLOSED, because {why}");
    }
    format!(
        "forbidden networks {}; forbidden bridges {}; bridges carrying VLAN {} and tag={} are forbidden; segments {}; a Webfold guest's hostname starts with {} or contains {}; non-Webfold guest ids {}; source: {}",
        p.0.forbidden.iter().map(|n| net_text(n.net)).collect::<Vec<_>>().join(", "),
        p.0.forbidden_bridges.join(", "),
        p.0.forbidden_vlan,
        p.0.forbidden_vlan,
        p.0.segments.iter().map(|s| format!("{} = VLAN {} bridges and {}", s.name, s.vlan, net_text(s.net))).collect::<Vec<_>>().join(", "),
        p.0.guest_prefixes.join(", "),
        p.0.guest_names.join(", "),
        p.0.known_non_webfold_vmids.join(", "),
        match p.0.source {
            PolicySource::Documentation => "the documentation policy (names no real network)",
            PolicySource::Private => "the private policy compiled into this build",
            PolicySource::Environment => "the private policy in TELOS_PLACEMENT_POLICY_JSON",
            PolicySource::Host(path) => path,
            PolicySource::Deployed { documentation, .. } => {
                if documentation { "the deployed policy's documentation placement map" } else { "the deployed policy's private placement map" }
            }
            PolicySource::Closed(_) => "closed",
        }
    )
}

/// `a.b.c.d/len` for a network.
fn net_text(net: ([u8; 4], u8)) -> String {
    format!(
        "{}.{}.{}.{}/{}",
        net.0[0], net.0[1], net.0[2], net.0[3], net.1
    )
}

/// Is this path inside a deployment tree? Any path with a `deploy` directory segment.
pub fn deploy_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase().replace('\\', "/");
    p.split('/').any(|seg| seg == "deploy")
}

/// The allow-list file, relative to a repository root.
pub const PLACEMENT_ALLOW: &str = ".telos/placement-allow";

fn is_placement_allow(path: &str) -> bool {
    path.to_ascii_lowercase().replace('\\', "/").ends_with(PLACEMENT_ALLOW)
}

/// `needle` in `lower`, not followed by an alphanumeric (so `vlan58` does not fire on `vlan589`).
fn contains_token(lower: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(i) = lower[from..].find(needle) {
        let at = from + i;
        let after = lower[at + needle.len()..].chars().next();
        if !after.map(|c| c.is_ascii_alphanumeric()).unwrap_or(false) {
            return true;
        }
        from = at + needle.len();
    }
    false
}

/// The forbidden literal in `text`, if any: an address in one of the policy's forbidden networks, or a bridge
/// assignment naming one of its forbidden bridges (`bridge=<name>` and the YAML `bridge: <name>` are the same
/// assignment), or the bare `vlan<forbidden vlan>`.
pub fn forbidden_literal(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let p = placement();
    for b in p.0.forbidden_bridges {
        let lit = format!("bridge={b}");
        if contains_token(&lower, &lit) {
            return Some(lit);
        }
    }
    let vlan_lit = format!("vlan{}", p.0.forbidden_vlan);
    if contains_token(&lower, &vlan_lit) {
        return Some(vlan_lit);
    }
    if let Some(b) = bridge_assignment(&lower) {
        return Some(format!("bridge={b}"));
    }
    forbidden_addresses(text).first().cloned()
}

/// The value of a `bridge = x` / `bridge: x` assignment in already-lowercased text, when that bridge is forbidden.
fn bridge_assignment(lower: &str) -> Option<String> {
    let b: Vec<char> = lower.chars().collect();
    let mut i = 0;
    while i + 6 <= b.len() {
        let word: String = b[i..i + 6].iter().collect();
        if word == "bridge" {
            let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == '_');
            let mut j = i + 6;
            while j < b.len() && (b[j] == ' ' || b[j] == '\t') {
                j += 1;
            }
            let assign = matches!(b.get(j), Some('=') | Some(':'));
            if before_ok && assign {
                j += 1;
                while j < b.len() && (b[j] == ' ' || b[j] == '\t') {
                    j += 1;
                }
                if matches!(b.get(j), Some('"') | Some('\'')) {
                    j += 1;
                }
                let start = j;
                while j < b.len() && !b[j].is_whitespace() && !matches!(b[j], ',' | '}' | ']' | '"' | '\'') {
                    j += 1;
                }
                let value: String = b[start..j].iter().collect();
                if bridge_forbidden(&value) {
                    return Some(value);
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    None
}

/// A write this command performs: the paths it writes and the text it writes.
#[derive(Clone, Debug, Default)]
pub struct WriteCandidate {
    pub paths: Vec<String>,
    pub text: String,
    /// The new text could not be read exactly (a shell write to the allow-list file).
    pub opaque: bool,
}

/// Tokens of a command with quoting preserved: `(word, was_quoted)`. `>` and `<` are their own tokens.
fn shell_words(text: &str) -> Vec<(String, bool, bool)> {
    // (word, quoted, separator-before)
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut have = false;
    let mut sep = true;
    let mut q: Option<char> = None;
    let push = |out: &mut Vec<(String, bool, bool)>, cur: &mut String, quoted: &mut bool, have: &mut bool, sep: &mut bool| {
        if *have {
            out.push((std::mem::take(cur), std::mem::replace(quoted, false), *sep));
            *have = false;
        }
        *sep = false;
    };
    for c in text.chars() {
        match q {
            Some(open) => {
                if c == open {
                    q = None;
                } else {
                    cur.push(c);
                    have = true;
                }
            }
            None => match c {
                '\'' | '"' => {
                    q = Some(c);
                    quoted = true;
                    have = true;
                }
                '>' | '<' => {
                    push(&mut out, &mut cur, &mut quoted, &mut have, &mut sep);
                    out.push((c.to_string(), false, sep));
                    sep = false;
                }
                c if c.is_whitespace() => {
                    push(&mut out, &mut cur, &mut quoted, &mut have, &mut sep);
                    sep = true;
                }
                ';' | '|' | '&' | '(' | ')' | '{' | '}' => {
                    push(&mut out, &mut cur, &mut quoted, &mut have, &mut sep);
                    out.push((c.to_string(), false, sep));
                    sep = true;
                }
                c => {
                    cur.push(c);
                    have = true;
                }
            },
        }
    }
    push(&mut out, &mut cur, &mut quoted, &mut have, &mut sep);
    out
}

/// Split tokens into segments on the separator tokens, keeping the separator that ENDED each segment: `|` (a pipe),
/// `;`, `&`, or a space for the last segment.
fn word_segments(tokens: &[(String, bool, bool)]) -> Vec<(Vec<(String, bool)>, char)> {
    let mut out = Vec::new();
    let mut cur: Vec<(String, bool)> = Vec::new();
    for (w, q, _) in tokens {
        if matches!(w.as_str(), ";" | "|" | "&" | "(" | ")" | "{" | "}") && !*q {
            if !cur.is_empty() {
                out.push((std::mem::take(&mut cur), w.chars().next().unwrap_or(' ')));
            }
        } else {
            cur.push((w.clone(), *q));
        }
    }
    if !cur.is_empty() {
        out.push((cur, ' '));
    }
    out
}

/// A BARE forbidden bridge name in the replacement of a substitution (`sed -i 's/vmbr362/vmbr9/'`): the write
/// classifier knows `bridge=vmbr9` and `bridge: vmbr9`, and a substitution can write the bridge without the keyword.
/// Only bridge-SHAPED tokens and the policy's named bridges are judged (`vmbr<digits>`, `vlan<digits>`, `br<digits>`,
/// `vmbr<digits>.<digits>`, and a named one), so a bare number or a path segment is not.
pub fn bare_forbidden_bridge(text: &str) -> Option<String> {
    let named = placement().0.forbidden_bridges;
    for tok in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')) {
        let t = tok.trim().to_ascii_lowercase();
        let bridge_shaped = (t.starts_with("vmbr") || t.starts_with("vlan") || t.starts_with("br")) && t.len() > 2;
        if (bridge_shaped || named.iter().any(|b| *b == t.as_str())) && bridge_forbidden(&t) {
            return Some(t);
        }
    }
    None
}

/// The command with the PATTERN side of every `s/pat/repl/` expression removed (`s/model = .*/model = "x"/` becomes
/// `s//model = "x"/`): a pattern is what the command matches, not what it writes, so a `model = .*` pattern must not
/// be read as a model operand.
pub fn strip_sed_patterns(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let starts = i == 0 || matches!(chars[i - 1], ' ' | '\t' | '\'' | '"' | ';' | '\n' | '=');
        if chars[i] == 's' && starts {
            if let Some(&d) = chars.get(i + 1) {
                if !d.is_alphanumeric() && d != '\\' {
                    let mut j = i + 2;
                    let mut seen = 0;
                    let mut repl_start = j;
                    let mut done = false;
                    while j < chars.len() {
                        if chars[j] == '\\' {
                            j += 2;
                            continue;
                        }
                        if chars[j] == d {
                            seen += 1;
                            if seen == 1 {
                                repl_start = j + 1;
                            } else if seen == 2 {
                                out.push('s');
                                out.push(d);
                                out.push(d);
                                out.extend(chars[repl_start..j].iter());
                                out.push(d);
                                i = j + 1;
                                done = true;
                                break;
                            }
                        }
                        j += 1;
                    }
                    if done {
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The replacement side of every `s/pat/repl/` expression in a sed or perl argument list. A substitution that REMOVES
/// a forbidden address is remediation, so the pattern is not judged: only what the command writes is.
pub fn sed_replacements(args: &[String]) -> String {
    let mut out = String::new();
    for a in args.iter().filter(|a| !a.starts_with('-')) {
        let chars: Vec<char> = a.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let starts_expr = i == 0 || matches!(chars[i - 1], ';' | '\n' | ' ');
            if chars[i] == 's' && starts_expr {
                if let Some(&d) = chars.get(i + 1) {
                    if !d.is_alphanumeric() {
                        let mut j = i + 2;
                        let mut seen = 0;
                        let mut seg_start = j;
                        while j < chars.len() {
                            if chars[j] == '\\' {
                                j += 2;
                                continue;
                            }
                            if chars[j] == d {
                                seen += 1;
                                if seen == 2 {
                                    out.push_str(&chars[seg_start..j].iter().collect::<String>());
                                    out.push('\n');
                                    while j < chars.len() && !matches!(chars[j], ';' | '\n') {
                                        j += 1;
                                    }
                                    break;
                                }
                                seg_start = j + 1;
                            }
                            j += 1;
                        }
                        i = j;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    out
}

/// Bounded content of the file operands a command reads (at most 8 files, 64 KiB each), so a copy, a pipe into `tee`
/// or a redirect can be judged on what it actually writes.
fn operand_file_text(command: &str, targets: &[String]) -> String {
    let (stripped, _) = split_heredocs(command);
    let mut out = String::new();
    let mut read = 0;
    for (w, quoted, _) in shell_words(&stripped) {
        if quoted || targets.contains(&w) || w.starts_with('-') || w.is_empty() || read >= 8 {
            continue;
        }
        if !(w.contains('/') || w.contains('.')) {
            continue;
        }
        if let Some(text) = read_bounded(&w) {
            out.push_str(&text);
            out.push('\n');
            read += 1;
        }
    }
    out
}

/// Every write this command performs: redirects, `tee`, `sed -i`, `cp`/`mv`/`install` onto, `dd of=`, and the patch
/// forms `git apply` and `patch`. A quoted token that holds a command is analysed as a command of its own, so a write
/// inside `ssh host '...'` is seen. A producer piped INTO `tee` (`echo 'bridge=vmbr9' | tee deploy/net/guest.yml`) is
/// part of what `tee` writes.
pub fn write_candidates(command: &str) -> Vec<WriteCandidate> {
    let (stripped, docs) = split_heredocs(command);
    let bodies: String = docs.iter().map(|d| d.body.as_str()).collect::<Vec<_>>().join("\n");
    let mut out = Vec::new();
    // the tokens of the segments that feed this one through a pipe: `echo X | tee f` writes X into f
    let mut upstream = String::new();
    for (seg, sep) in word_segments(&shell_words(&stripped)) {
        let seg_text: String = seg.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join("\n");
        'segment: {
            // a quoted token holding whitespace is a command of its own
            for (w, quoted) in &seg {
                if *quoted && w.contains(' ') {
                    out.extend(write_candidates(w));
                }
            }
            let words: Vec<String> = seg.iter().map(|(w, _)| w.clone()).collect();
            let Some((cmd, args)) = command_of(&words) else { break 'segment };
            let args: Vec<String> = args.to_vec();
            let mut targets: Vec<String> = Vec::new();
            let mut text = String::new();
            // redirections
            for (i, (w, quoted)) in seg.iter().enumerate() {
                if !*quoted && w == ">" {
                    let mut j = i + 1;
                    while j < seg.len() && seg[j].0 == ">" {
                        j += 1;
                    }
                    if let Some((t, _)) = seg.get(j) {
                        if t != "&" && !t.is_empty() {
                            targets.push(t.clone());
                        }
                    }
                }
            }
            let in_place = matches!(cmd, "sed" | "perl") && args.iter().any(|a| a == "--in-place" || (a.starts_with('-') && !a.starts_with("--") && a.contains('i')));
            let script_only = matches!(cmd, "sed" | "perl");
            match cmd {
                "tee" => targets.extend(args.iter().filter(|a| !a.starts_with('-')).cloned()),
                "sed" | "perl" => {
                    if in_place {
                        targets.extend(args.iter().filter(|a| !a.starts_with('-')).cloned());
                    }
                    let repl = sed_replacements(&args);
                    // a substitution can write a BARE bridge name (`s/vmbr362/vmbr9/`), which the assignment
                    // classifier cannot see: judge it as the assignment it stands for
                    if in_place {
                        if let Some(b) = bare_forbidden_bridge(&repl) {
                            text.push_str(&format!("\nbridge={b}\n"));
                        }
                    }
                    text.push_str(&repl);
                }
                "cp" | "mv" | "install" => {
                    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
                    if let Some(last) = files.last() {
                        targets.push((*last).clone());
                    }
                    text.push_str(&args.join(" "));
                }
                "dd" => {
                    for a in &args {
                        if let Some(v) = a.strip_prefix("of=") {
                            targets.push(v.to_string());
                        }
                        // `dd if=bad.yml of=deploy/net/guest.yml` copies what `if=` names
                        if let Some(v) = a.strip_prefix("if=") {
                            text.push('\n');
                            text.push_str(&read_bounded(v).unwrap_or_default());
                        }
                    }
                }
                "git" if args.first().map(String::as_str) == Some("apply") => {
                    out.extend(patch_candidates(&args, &bodies));
                    break 'segment;
                }
                "patch" => {
                    out.extend(patch_candidates(&args, &bodies));
                    break 'segment;
                }
                _ => {}
            }
            if targets.is_empty() {
                break 'segment;
            }
            // the new text: everything the segment carries except the target paths themselves, plus what the command
            // reads (a sed/perl substitution is judged on its replacement, so a forbidden address can still be removed)
            if !script_only {
                // one token per LINE: a quoted argument IS the line it writes, so `echo '# 192.0.2.0/24 is forbidden'`
                // is a comment line in the file and a comment is not a placement
                for (w, quoted) in &seg {
                    if *quoted || !targets.contains(w) {
                        text.push('\n');
                        text.push_str(w);
                    }
                }
                text.push('\n');
                text.push_str(&operand_file_text(command, &targets));
            }
            if cmd == "tee" {
                text.push('\n');
                text.push_str(&upstream);
            }
            text.push('\n');
            text.push_str(&bodies);
            // printf-style escapes become the lines they write
            let text = text.replace("\\n", "\n");
            // a shell write to the allow-list cannot be read exactly, so it is opaque: `write_refusal` refuses it
            let opaque = targets.iter().any(|t| is_placement_allow(t));
            out.push(WriteCandidate { paths: targets, text, opaque });
        }
        if sep == '|' {
            upstream.push('\n');
            upstream.push_str(&seg_text);
        } else {
            upstream.clear();
        }
    }
    out
}

/// `git apply` / `patch`: the paths come from the `+++ ` headers and the new text from the added lines.
fn patch_candidates(args: &[String], bodies: &str) -> Vec<WriteCandidate> {
    let mut text = String::new();
    for a in args {
        if !a.starts_with('-') {
            text.push_str(&read_bounded(a).unwrap_or_default());
        }
    }
    text.push_str(bodies);
    let extra: Vec<String> = shell_words(&text).into_iter().map(|(w, _, _)| w).collect();
    for w in extra {
        text.push(' ');
        text.push_str(&w);
    }
    let mut paths = Vec::new();
    let mut added = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("+++ ") {
            paths.push(rest.trim().trim_start_matches("b/").to_string());
        } else if line.starts_with('+') && !line.starts_with("+++") {
            added.push_str(line);
            added.push('\n');
        }
    }
    if paths.is_empty() {
        return Vec::new();
    }
    vec![WriteCandidate { paths, text: added, opaque: false }]
}

/// The nearest ancestor of `path` that is a GIT repository (`.git` present). The committed baseline of the allow-list
/// can only be read from one of these.
fn git_root_of(path: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(p)
    };
    let mut dir = abs.parent()?.to_path_buf();
    for _ in 0..16 {
        if dir.join(".git").exists() {
            return Some(dir);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

/// The COMMITTED text of the allow-list that governs `path`: `git show HEAD:.telos/placement-allow`.
///
/// `None` when git is unavailable, `path` is not in a git repository, the file is untracked, or the comparison cannot
/// be made for any other reason. Every caller then FAILS CLOSED: no coverage is granted from a file that cannot be
/// compared with a commit, and no write to the allow-list is allowed.
///
/// The working tree is deliberately NOT read: an allow-list an agent can widen in place is not an allow-list, it is a
/// switch (review of item 286, finding F1).
pub fn committed_allow_text(path: &str) -> Option<String> {
    let root = git_root_of(path)?;
    let out = std::process::Command::new("git")
        .arg("--no-pager")
        .arg("-C")
        .arg(&root)
        .arg("show")
        .arg(format!("HEAD:{PLACEMENT_ALLOW}"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The entries of a `.telos/placement-allow` file: the matcher before ` # reason`.
pub fn allow_entries(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split(" #").next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// `*` matches any run of characters that does not cross `/`; `**` crosses it. Everything else is literal. The hook is
/// std-only, so a matcher is a glob, not a regular expression.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        if p.len() >= 2 && p[0] == '*' && p[1] == '*' {
            return (0..=t.len()).any(|i| go(&p[2..], &t[i..]));
        }
        if p[0] == '*' {
            return (0..=t.len()).filter(|i| !t[..*i].contains(&'/')).any(|i| go(&p[1..], &t[i..]));
        }
        !t.is_empty() && p[0] == t[0] && go(&p[1..], &t[1..])
    }
    go(&p, &t)
}

/// Is this write covered by an allow-list entry? Every entry is tried BOTH ways, because a matcher that names a path
/// and a matcher that names a line cannot be told apart by their shape (an address contains a `/`): an entry that
/// matches the path covers the whole file, and otherwise every line carrying a forbidden literal must be covered by
/// some entry.
pub fn allowed_by(entries: &[String], path: &str, text: &str) -> bool {
    if entries.is_empty() {
        return false;
    }
    let norm = path.to_ascii_lowercase().replace('\\', "/");
    let covers_path = entries.iter().any(|e| {
        let e = e.to_ascii_lowercase();
        glob_match(&e, &norm) || norm.ends_with(e.trim_start_matches('/'))
    });
    if covers_path {
        return true;
    }
    let offending: Vec<&str> = text.lines().filter(|l| !is_comment_line(l) && forbidden_literal(l).is_some()).collect();
    !offending.is_empty()
        && offending.iter().all(|l| {
            let lower = l.trim().to_ascii_lowercase();
            entries.iter().any(|e| glob_match(&e.to_ascii_lowercase(), &lower))
        })
}

/// The allow-list entries that govern `path`, read from the COMMITTED version only. A baseline that cannot be read
/// grants nothing (fail closed).
pub fn allow_list_for(path: &str) -> Vec<String> {
    committed_allow_text(path).map(|t| allow_entries(&t)).unwrap_or_default()
}

/// May `new` replace the allow-list at `path`? Every line of the new content must already be a line of the COMMITTED
/// version, so deleting lines is allowed and adding or editing one is refused. `baseline` is `None` when the committed
/// version could not be read: then the write is refused (fail closed).
///
/// The refusal names the committed baseline, because the only way to widen the list is a commit.
pub fn allow_write_refusal(path: &str, baseline: Option<&str>, new: &str) -> Option<String> {
    let remedy = placement_remedy(&placement());
    let Some(base) = baseline else {
        return Some(format!(
            "the committed version of `{path}` could not be read (git is unavailable, the file is untracked, or the repository cannot be compared), so this write is REFUSED: the allow-list fails closed. Widen it the way code changes: a commit, a review, a rebuild from main. {remedy}."
        ));
    };
    let old: Vec<&str> = base.lines().collect();
    let added: Vec<&str> = new.lines().filter(|l| !old.contains(l)).collect();
    if added.is_empty() {
        return None;
    }
    let shown: String = base.lines().map(|l| format!("\n  {l}")).collect::<String>();
    Some(format!(
        "`{path}` may only LOSE lines: this write adds or edits {} line(s) that are not in the committed version ({}). The committed baseline is:{shown}\nThe allow-list is the owner's and it changes the way code changes: a commit, a review, a rebuild from main. {remedy}.",
        added.len(),
        added.iter().map(|l| format!("`{}`", l.chars().take(80).collect::<String>())).collect::<Vec<_>>().join(", ")
    ))
}

/// R-P part 2: a write into a deployment tree whose new text carries a forbidden literal.
pub fn write_refusal(paths: &[String], text: &str, opaque: bool) -> Option<String> {
    let p = placement();
    let remedy = placement_remedy(&p);
    if let Some(why) = p.closed_why() {
        // nothing can be judged without a policy: a write into a deployment tree, or to the allow-list, fails closed
        return paths.iter().any(|path| is_placement_allow(path) || deploy_path(path))
            .then(|| format!("a write into the deployment tree cannot be judged, because {why}: it is REFUSED (fail closed). {POLICY_REMEDY}."));
    }
    for path in paths {
        if is_placement_allow(path) {
            if opaque {
                return Some(format!(
                    "`{path}` may only be changed through the write/edit tool, whose new text can be read exactly and compared with the committed version; this shell write is refused. {remedy}."
                ));
            }
            let baseline = committed_allow_text(path);
            if let Some(m) = allow_write_refusal(path, baseline.as_deref(), text) {
                return Some(m);
            }
            continue;
        }
        if !deploy_path(path) {
            continue;
        }
        let Some(lit) = forbidden_literal_in_write(text) else { continue };
        if allowed_by(&allow_list_for(path), path, text) {
            continue;
        }
        return Some(format!(
            "this writes `{lit}` into the deployment tree (`{path}`). {remedy}. If a README must say an address is forbidden, list the path or the line in {PLACEMENT_ALLOW}; that file is read from its COMMITTED version and may only lose lines."
        ));
    }
    None
}

/// A `-m` operand is only read as a model when it has the shape `provider/model`: `git commit -m 'fix the kimi/k2 bug'`
/// is a commit message, not a model.
pub fn looks_like_model_id(s: &str) -> bool {
    let mut it = s.splitn(2, '/');
    let (a, b) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    !a.is_empty()
        && !b.is_empty()
        && a.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && b.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
}

/// The agent CLIs the fleet launches (`orca agent installed` on the owner's host): `-m` is read as a model only in a
/// segment that LAUNCHES one of these. A new runtime is outside the floor until it is added here; `--model` needs no
/// entry, because it is read on any command.
pub const MODEL_LAUNCHERS: &[&str] = &[
    "pi", "claude", "claude-agent-teams", "codex", "opencode", "orca", "orca-ide", "codebuddy", "antigravity", "goose", "droid",
];

/// The NON-AGENT binaries that LOAD A CHECKPOINT: their `--model` / `-m` / `--hf-repo` operand is a weights path or a
/// Hugging Face repo, not an agent model pool. Adding one is a reviewed edit: a binary belongs here only if it
/// serves weights and never selects the model an AGENT runs on.
pub const SERVING_BINARIES: &[&str] = &[
    "llama-server", "llama-cli", "llama-bench", "vllm", "sglang", "magnitude", "strata",
];

/// Does this segment run a checkpoint-serving binary? The command word is read past wrappers (`nice llama-server ...`),
/// and `python -m vllm[.entrypoints...]` / `python -m sglang.launch_server` name the module's program. It is deliberately
/// NOT read through inner runners: `bash -c "llama-server ... ; pi --model x"` must not exempt pi's operand.
fn launches_serving_binary(words: &[String]) -> bool {
    let Some((cmd, args)) = command_of(words) else { return false };
    if SERVING_BINARIES.contains(&cmd) {
        return true;
    }
    if cmd == "python" || cmd == "python3" || cmd.starts_with("python3.") {
        if let Some(i) = args.iter().position(|a| a == "-m") {
            if let Some(module) = args.get(i + 1) {
                let program = module.split('.').next().unwrap_or(module);
                return SERVING_BINARIES.contains(&program);
            }
        }
    }
    false
}

/// Is this operand an EXISTING checkpoint file - an ABSOLUTE path to a regular file? A model id is never an
/// absolute path, so this can only be a checkpoint. The filesystem is read at check time: a nonexistent path (or a
/// directory) is not exempt, so a lane cannot smuggle an id as a fake path. The exemption is applied only to the
/// composed id: when a `--provider` pins the operand to `provider/model`, it is judged as a pool id and never as a
/// path (a bare `k2` or a `./zai/glm-5.4` with such a file present is still the pool it names).
fn is_existing_checkpoint(operand: &str) -> bool {
    let p = operand.trim().trim_matches(|c| c == '\'' || c == '"');
    p.starts_with('/') && std::path::Path::new(p).is_file()
}

/// Commands that run another command: an argument of one of these is read as a command of its own, so
/// `ssh host 'pi -m x'` and `bash -c "pi -m x"` launch an agent.
const INNER_RUNNERS: &[&str] = &[
    "ssh", "scp", "bash", "sh", "zsh", "dash", "ksh", "ash", "eval", "xargs", "box-run", "pct", "qm", "env", "nice", "time", "timeout",
    "sudo", "nohup", "stdbuf", "command", "exec",
];

/// Does this segment LAUNCH an agent runtime? The command word is examined, and the arguments of a command that runs
/// another command (`ssh`, `bash -c`, `pct exec`, ...) are read as commands of their own. An unrelated path that merely
/// contains `pi` (`git commit -m 'kimi/k2' -- src/api/pi`) is not a launch.
pub fn launches_agent(words: &[String], depth: u8) -> bool {
    if depth > 4 {
        return false;
    }
    let Some((cmd, args)) = command_of(words) else { return false };
    if MODEL_LAUNCHERS.contains(&cmd) {
        return true;
    }
    if !INNER_RUNNERS.contains(&cmd) {
        return false;
    }
    args.iter().any(|a| {
        if !a.contains(char::is_whitespace) {
            return MODEL_LAUNCHERS.contains(&base(a));
        }
        let sub: Vec<String> = a.split_whitespace().map(str::to_string).collect();
        launches_agent(&sub, depth + 1)
    })
}

/// The model operands a COMMAND LINE names: `--model X` / `--model=X` and `--agent X` / `--agent=X` on ANY command
/// (a command that configures an agent with a model operand), and `-m X` / `-mX` in a segment that launches an agent
/// runtime.
///
/// This is the whole of R-M's command half (review of item 286, finding F2): a READ whose text happens to carry a
/// `model = "..."` assignment - `grep -n 'model = "foo/bar"' agent.toml`, `sed -n '/model =/p'`, `git log -S`,
/// `echo`, a commit message - is not a model operand and is never refused. Only a WRITE of such a line is
/// ([`model_config_lines`] over the new text).
pub fn model_flag_operands(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (words, _) in split_segments(text) {
        let launches = launches_agent(&words, 0);
        // a serving binary's `--model` / `-m` / `--hf-repo` operand is a checkpoint, not a pool id
        let serving = launches_serving_binary(&words);
        // a quoted inner command is one word here: flatten it so its flags are read too
        let flat: Vec<String> = words.iter().flat_map(|w| w.split_whitespace().map(str::to_string)).collect();
        // `--provider P --model M` (pi's split spelling) names the model `P/M`: the requested provider stays pinned to
        // the operand, so the split form is judged by the same policy line as `--model P/M` (incident 1).
        let flag_value = |flag: &str| -> Option<String> {
            flat.iter().enumerate().find_map(|(i, w)| {
                let l = w.to_ascii_lowercase();
                l.strip_prefix(&format!("{flag}="))
                    .map(str::to_string)
                    .or_else(|| (l == flag).then(|| flat.get(i + 1).map(|v| v.to_ascii_lowercase())).flatten())
            })
        };
        let provider = flag_value("--provider").filter(|p| !p.is_empty() && !p.starts_with('-'));
        // The path exemption is judged on the COMPOSED id, never before the pin: a provider-pinned operand is a
        // pool id, so an operand that merely happens to be an existing file cannot exempt it.
        let path_exempt = |raw: &str| provider.is_none() && is_existing_checkpoint(raw);
        // pi resolves `--model` INSIDE `--provider`, so `--provider openrouter --model openai/gpt-x` is openrouter's
        // `openai/gpt-x`: the provider is prefixed unless the operand already starts with it, never dropped
        let pin = |v: String| match &provider {
            Some(p) if !v.starts_with(&format!("{p}/")) => format!("{p}/{v}"),
            _ => v,
        };
        let seg_start = out.len();
        for (i, w) in flat.iter().enumerate() {
            let l = w.to_ascii_lowercase();
            // `--agent claude` names an agent, not a model: it is read as a model only when it has the shape
            // provider/model. `--model` always names a model.
            for flag in ["--model", "--agent"] {
                // the operand as WRITTEN (the filesystem test is case-sensitive), lowercased for the policy
                let raw = if l.starts_with(&format!("{flag}=")) {
                    w.split_once('=').map(|(_, v)| v.to_string())
                } else if l == flag {
                    flat.get(i + 1).cloned()
                } else {
                    None
                };
                if let Some(raw) = raw {
                    let v = raw.to_ascii_lowercase();
                    // a serving binary loads a checkpoint: its model operand is never a pool id
                    if flag == "--model" && serving {
                        continue;
                    }
                    if (flag == "--model" || looks_like_model_id(&v)) && !path_exempt(&raw) {
                        out.push(v);
                    }
                }
            }
            if !launches {
                continue;
            }
            // `--models a,b` configures the models an agent session may switch to (pi: "model patterns for Ctrl+P
            // cycling"): each one is a model the agent is configured with, so every one is judged (incident 1: the
            // plural spelling passed the floor while the singular was refused). A pattern that is not a listed
            // provider/model id is refused as unlisted, exactly as it is after `--model`.
            let models = if l.starts_with("--models=") {
                w.split_once('=').map(|(_, v)| v.to_string())
            } else if l == "--models" {
                flat.get(i + 1).cloned()
            } else {
                None
            };
            if let Some(list) = models {
                out.extend(
                    list.split(',')
                        .map(str::trim)
                        .filter(|m| !m.is_empty() && !path_exempt(m))
                        .map(str::to_ascii_lowercase),
                );
                continue;
            }
            if l == "-m" {
                if let Some(raw) = flat.get(i + 1) {
                    if looks_like_model_id(&raw.to_ascii_lowercase()) && !serving && !path_exempt(raw) {
                        out.push(raw.to_ascii_lowercase());
                    }
                }
            } else if let Some(v) = l.strip_prefix("-m") {
                let raw = &w[2..];
                if looks_like_model_id(v) && !serving && !path_exempt(raw) {
                    out.push(v.to_string());
                }
            }
        }
        if provider.is_some() {
            for o in &mut out[seg_start..] {
                *o = pin(std::mem::take(o));
            }
        }
    }
    out.retain(|o| !o.is_empty());
    out
}

/// The models named by a `model = "X"` / `model: "X"` / `"model": "X"` / `model=X` CONFIGURATION LINE in `text`.
///
/// This is judged only over text that is WRITTEN (a write/edit payload, or the new text of a shell write), never over
/// a command that merely reads or quotes one.
pub fn model_config_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i + 5 <= b.len() {
        let word: String = b[i..i + 5].iter().collect();
        if word.eq_ignore_ascii_case("model") {
            let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == '_' || b[i - 1] == '-');
            let mut j = i + 5;
            let after_word = b.get(i + 5).map(|c| !c.is_ascii_alphanumeric() && *c != '_' && *c != '-').unwrap_or(false);
            if matches!(b.get(j), Some('"') | Some('\'')) {
                j += 1;
            }
            // any whitespace separates the word from its separator: a shell write's text is flattened one token per
            // LINE, so `echo 'model = "kimi/k2"' > config.toml` reaches here as `model` / `=` / `kimi/k2`
            while j < b.len() && b[j].is_whitespace() {
                j += 1;
            }
            let after_ok = b.get(j).map(|c| *c == '=' || *c == ':').unwrap_or(false);
            if before_ok && after_ok && after_word {
                j += 1;
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                let quoted = matches!(b.get(j), Some('\'') | Some('"'));
                if quoted {
                    j += 1;
                }
                let start = j;
                while j < b.len() && !(b[j].is_whitespace() || b[j] == '\'' || b[j] == '"' || b[j] == ',' || b[j] == '}') {
                    j += 1;
                }
                let v: String = b[start..j].iter().collect::<String>().to_ascii_lowercase();
                if !v.is_empty() {
                    out.push(v);
                }
                // advance by ONE, not past the value: a `model` word inside the value (`s/model = .*/model = "x"/`)
                // is itself an assignment and must still be read
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    out.retain(|o| !o.is_empty());
    out
}

/// Every model operand `text` names, both halves: the flags of a command line and the configuration lines. Used by
/// the table harnesses to derive an expectation; the floor itself judges the two halves separately.
pub fn model_operands(text: &str) -> Vec<String> {
    let mut out = model_flag_operands(text);
    out.extend(model_config_lines(text));
    out.retain(|o| !o.is_empty());
    out
}

/// One entry of the policy: a provider-wide `[[pool]]` or a per-model `[[model]]`. Both carry the same fields; a
/// `[[model]]` entry is looked up BEFORE the pool of its provider, so a provider's exhaustion never refuses a model
/// that has an entry of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    pub name: String,
    pub state: String,
    pub until: Option<String>,
    /// `reset = "daily"`: the entry lapses at the next 00:00 UTC (a per-day quota, not a fixed date).
    pub reset: Option<String>,
    pub lanes: Option<String>,
    pub reason: Option<String>,
}

impl Pool {
    fn blank() -> Pool {
        Pool { name: String::new(), state: String::new(), until: None, reset: None, lanes: None, reason: None }
    }
    /// The policy line that decides this entry, quoted in a refusal.
    pub fn line(&self) -> String {
        let head = if self.name.contains('/') { format!("[[model]] id = \"{}\"", self.name) } else { format!("[[pool]] name = \"{}\"", self.name) };
        let mut s = format!("{head} state = \"{}\"", self.state);
        if let Some(u) = &self.until {
            s.push_str(&format!(" until = \"{u}\""));
        }
        if let Some(r) = &self.reset {
            s.push_str(&format!(" reset = \"{r}\""));
        }
        s
    }
    /// When this entry stops refusing, as unix seconds: an explicit `until`, or the next 00:00 UTC for `reset = "daily"`.
    pub fn lapses_at(&self, now: i64) -> Option<i64> {
        if let Some(u) = self.until.as_deref().and_then(rfc3339_to_unix) {
            return Some(u);
        }
        match self.reset.as_deref() {
            Some("daily") => Some((now / 86400 + 1) * 86400),
            _ => None,
        }
    }
}

/// The model policy as the agent reads it, derived from the compiled policy text (never hand-written beside it, which
/// is how the delivered R-M rule came to promise an openai-codex date the policy had dropped: incident 1). It names
/// each entry's state and, for an exhausted one, its `until`, its daily reset, or that it has NO end date. It carries
/// no clock, so the delivered text is the same at every hour.
pub fn pools_summary(toml: &str) -> String {
    let (pools, models) = parse_pools(toml);
    let version = toml
        .lines()
        .find_map(|l| l.trim().strip_prefix("version").map(|v| v.trim_start_matches([' ', '=']).trim().to_string()))
        .unwrap_or_else(|| "?".into());
    pools_summary_parts(&pools, &models, POLICY_FILE, Some(version))
}

/// [`pools_summary`] over the tables in force: the deployed artefact's entries under its digest, else the
/// compiled-in file under its name.
pub fn pools_summary_of(tables: &PolicyTables) -> String {
    let version = match &tables.origin {
        policy_tables::PolicyOrigin::Deployed(_) => None,
        policy_tables::PolicyOrigin::Bootstrap { .. } => POOLS_POLICY.lines().find_map(|l| {
            l.trim()
                .strip_prefix("version")
                .map(|v| v.trim_start_matches([' ', '=']).trim().to_string())
        }),
    };
    pools_summary_parts(
        &tables.pools,
        &tables.models,
        &tables.pools_label(),
        version,
    )
}

fn pools_summary_parts(
    pools: &[Pool],
    models: &[Pool],
    label: &str,
    version: Option<String>,
) -> String {
    let describe = |e: &Pool, star: bool| {
        let name = if star {
            format!("{}/*", e.name)
        } else {
            e.name.clone()
        };
        let when = match (e.state.as_str(), &e.until, &e.reset) {
            ("exhausted", Some(u), _) => format!(" until {u}"),
            ("exhausted", None, Some(r)) => format!(" until the next {r} reset"),
            ("exhausted", None, None) => " with NO end date (policy hold; provider quota unknown)".into(),
            _ => String::new(),
        };
        format!("{name} {}{when}", e.state)
    };
    let mut parts: Vec<String> = pools.iter().map(|p| describe(p, true)).collect();
    parts.extend(models.iter().map(|m| describe(m, false)));
    parts.push("anything unlisted refused".into());
    match version {
        Some(v) => format!("{label} version {v}: {}", parts.join("; ")),
        None => format!("{label}: {}", parts.join("; ")),
    }
}

/// The parsed policy: every entry, in file order.
pub fn parse_pools(toml: &str) -> (Vec<Pool>, Vec<Pool>) {
    let mut pools = Vec::new();
    let mut models = Vec::new();
    let mut cur_pool: Option<Pool> = None;
    let mut cur_model: Option<Pool> = None;
    let unquote = |v: &str| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match line {
            "[[pool]]" => {
                if let Some(p) = cur_pool.take() {
                    pools.push(p);
                }
                // an open [[model]] block ends here too: dropping it would silently lose an entry
                if let Some(m) = cur_model.take() {
                    models.push(m);
                }
                cur_pool = Some(Pool::blank());
                continue;
            }
            "[[model]]" => {
                if let Some(p) = cur_pool.take() {
                    pools.push(p);
                }
                if let Some(m) = cur_model.take() {
                    models.push(m);
                }
                cur_model = Some(Pool::blank());
                continue;
            }
            _ => {}
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), unquote(v));
        let slot = cur_pool.as_mut().or(cur_model.as_mut());
        let Some(e) = slot else { continue };
        match k {
            "name" => e.name = v.to_ascii_lowercase(),
            "id" => e.name = v.to_ascii_lowercase(),
            "state" => e.state = v.to_ascii_lowercase(),
            "until" => e.until = Some(v),
            "reset" => e.reset = Some(v.to_ascii_lowercase()),
            "lanes" => e.lanes = Some(v),
            "reason" => e.reason = Some(v),
            _ => {}
        }
    }
    if let Some(p) = cur_pool.take() {
        pools.push(p);
    }
    if let Some(m) = cur_model.take() {
        models.push(m);
    }
    (pools, models)
}

/// The allowed model ids of the policy (the entries with `state = "allowed"`).
pub fn allowed_models(toml: &str) -> Vec<String> {
    parse_pools(toml).1.into_iter().filter(|m| m.state == "allowed").map(|m| m.name).collect()
}

/// `2026-12-11T13:00:00Z` (or with an offset) as unix seconds.
pub fn rfc3339_to_unix(s: &str) -> Option<i64> {
    let t = s.trim();
    let b = t.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // days from civil (Howard Hinnant's algorithm)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut ts = days * 86400 + h * 3600 + mi * 60 + sec;
    let tail = &t[19..];
    let tail = tail.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(rest) = tail.strip_prefix('+').or_else(|| tail.strip_prefix('-')) {
        let sign = if tail.starts_with('-') { -1 } else { 1 };
        let (oh, om) = (rest.get(0..2)?.parse::<i64>().ok()?, rest.get(3..5).or_else(|| rest.get(2..4))?.parse::<i64>().ok()?);
        ts -= sign * (oh * 3600 + om * 60);
    } else if !tail.is_empty() && !tail.eq_ignore_ascii_case("z") {
        return None;
    }
    Some(ts)
}

/// R-M over a list of model operands: is any of them forbidden? `now` is unix seconds.
///
/// Resolution, in order: the absolute bans; the model's own entry; the entry of its provider; and otherwise
/// REFUSED, because a floor that allows whatever is new is not a floor. Every refusal names the MODEL and the
/// policy line that decided it. The entries are the tables in force (`policy_tables`): the deployed artefact's
/// when one is in force, else the compiled-in `pools.toml`.
pub fn refuse_model_operands(operands: Vec<String>, now: i64) -> Option<String> {
    let tables = policy_tables::tables();
    refuse_model_operands_by(
        &tables.pools,
        &tables.models,
        &tables.absolute_bans,
        &tables.pools_label(),
        tables.pools_change_route(),
        operands,
        now,
    )
}

/// [`refuse_model_operands`] over explicit entries, for a table test and for the deployed reader.
#[allow(clippy::too_many_arguments)]
pub fn refuse_model_operands_by(
    pools: &[Pool],
    models: &[Pool],
    absolute_bans: &[String],
    label: &str,
    change_route: &str,
    operands: Vec<String>,
    now: i64,
) -> Option<String> {
    for op in operands {
        // a sed replacement escapes the delimiter (`kimi-coding\/k3.1-pro`); the model id is the unescaped text
        let op = op
            .trim()
            .trim_matches(|c| c == '\'' || c == '"')
            .replace("\\/", "/")
            .to_ascii_lowercase();
        if op.is_empty() {
            continue;
        }
        if let Some(banned) = absolute_bans
            .iter()
            .find(|b| op == **b || op.starts_with(&format!("{b}/")))
        {
            return Some(format!(
                "the model `{op}` is in the pool `{banned}`, which the owner banned absolutely: no override exists, not even in the policy file. {POOL_REMEDY}."
            ));
        }
        // the model's own entry wins over its provider's
        let entry = models.iter().find(|m| m.name == op).or_else(|| {
            let pool = op.split('/').next().unwrap_or(&op);
            pools.iter().find(|p| p.name == pool)
        });
        let Some(e) = entry else {
            return Some(format!(
                "the model `{op}` is not listed in {label}, and an unlisted model is refused. To allow it, make {change_route}:\n[[model]]\nid = \"{op}\"\nstate = \"allowed\""
            ));
        };
        match e.state.as_str() {
            "allowed" => continue,
            "banned" => {
                return Some(format!(
                    "the model `{op}` is banned by the owner ({label}: {}). {POOL_REMEDY}.",
                    e.line()
                ));
            }
            "exhausted" => match e.lapses_at(now) {
                Some(until) if now < until => {
                    return Some(format!(
                        "the model `{op}` is exhausted until {} ({label}: {}{}). {POOL_REMEDY}.",
                        e.until.clone().unwrap_or_else(|| format!("the next daily reset ({})", e.reset.clone().unwrap_or_default())),
                        e.line(),
                        e.reason.as_ref().map(|r| format!("; {r}")).unwrap_or_default()
                    ));
                }
                Some(_) => continue, // the exhaustion has lapsed: the route answers again
                None => {
                    return Some(format!(
                        "the model `{op}` is exhausted with no end date ({label}: {}{}). {NO_END_DATE}. {POOL_REMEDY}.",
                        e.line(),
                        e.reason.as_ref().map(|r| format!("; {r}")).unwrap_or_default()
                    ));
                }
            },
            _ => continue,
        }
    }
    None
}

/// R-M over a COMMAND LINE: only a command that launches or configures an agent with a model operand
/// ([`model_flag_operands`]). A read whose text carries a `model = "..."` assignment is not a model operand.
pub fn model_launch_refusal(command: &str, now: i64) -> Option<String> {
    refuse_model_operands(model_flag_operands(command), now)
}

/// R-M over text that is WRITTEN: a `model = "X"` / `model: "X"` configuration line in the new content
/// ([`model_config_lines`]).
pub fn model_write_refusal(new_text: &str, now: i64) -> Option<String> {
    refuse_model_operands(model_config_lines(new_text), now)
}

/// R-M over both halves at once (the table harnesses derive an expectation from this).
pub fn model_pool_refusal(text: &str, now: i64) -> Option<String> {
    refuse_model_operands(model_operands(text), now)
}

/// The text an edit/write payload carries as its new content.
fn edit_text(input: &Value) -> String {
    // Pi's `edit` tool spells the written text `newText`; the Claude/Codex forms use the snake-case keys.
    ["new_string", "newText", "content", "new_str", "patch", "input", "text"]
        .iter()
        .filter_map(|k| input.get(*k).and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The path an edit/write payload targets.
fn edit_path(input: &Value) -> String {
    ["file_path", "path", "notebook_path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .unwrap_or("")
        .to_string()
}

/// The flags whose VALUE is prose: a commit message, a PR or issue comment, an Operately comment, a report. A forbidden
/// address quoted in a message is history, not a placement, so the value is not judged. `-m` is in the list only for
/// R-P: for R-M `-m` is also how an agent is told which model to run.
const MESSAGE_FLAGS: &[&str] = &["--message", "--body", "--text", "--title", "--subject", "--question", "--description", "--body-file", "--text-file", "--question-file"];

/// The command with two kinds of prose removed: a word-initial unquoted `#` comment to the end of its line, and the
/// value of a message flag. Quoting is preserved so an inner remote command is still read.
///
/// `strip_comments` must be FALSE when the text has already been flattened (the write candidate's own text, where the
/// quotes are gone and a quoted `#` would look like a comment): there, comment LINES are recognised by
/// [`is_comment_line`] instead.
pub fn judged_text(command: &str, short_m_is_a_message: bool) -> String {
    judged(command, short_m_is_a_message, true)
}

pub fn judged(command: &str, short_m_is_a_message: bool, strip_comments: bool) -> String {
    let mut out = String::new();
    for line in command.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut kept: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut quoted = false;
        let mut have = false;
        let mut q: Option<char> = None;
        let mut drop_next = false;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            match q {
                Some(open) => {
                    if c == open {
                        q = None;
                    } else {
                        cur.push(c);
                    }
                    have = true;
                }
                None => match c {
                    '\'' | '"' => {
                        q = Some(c);
                        quoted = true;
                        have = true;
                    }
                    '#' if strip_comments && !have && (i == 0 || chars[i - 1].is_whitespace() || matches!(chars[i - 1], ';' | '|' | '&' | '(')) => {
                        break; // a comment: the rest of the line is prose
                    }
                    c if c.is_whitespace() => {
                        if have {
                            let w = std::mem::take(&mut cur);
                            let was_quoted = std::mem::replace(&mut quoted, false);
                            have = false;
                            if !std::mem::take(&mut drop_next) {
                                let is_flag = MESSAGE_FLAGS.contains(&w.as_str()) || (short_m_is_a_message && w == "-m");
                                kept.push(if was_quoted { format!("'{w}'") } else { w });
                                if is_flag {
                                    drop_next = true;
                                }
                            }
                        }
                    }
                    c => {
                        cur.push(c);
                        have = true;
                    }
                },
            }
            i += 1;
        }
        if have && !drop_next {
            let w = std::mem::take(&mut cur);
            kept.push(if quoted { format!("'{w}'") } else { w });
        }
        out.push_str(&kept.join(" "));
        out.push('\n');
    }
    out
}

/// Is this line a comment? A forbidden literal in a comment names a network to say it is forbidden; it is not a
/// placement and is not judged.
pub fn is_comment_line(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with('#') || t.starts_with("//") || t.starts_with(';') || t.starts_with("<!--")
}

/// The forbidden literal in `text`, ignoring comment lines.
pub fn forbidden_literal_in_write(text: &str) -> Option<String> {
    text.lines().filter(|l| !is_comment_line(l)).find_map(forbidden_literal)
}

// ---------------------------------------------------------------------------
// R-T: a rich-text write carries plain text, never a stored wrapper
// ---------------------------------------------------------------------------

/// How deep [`field_values`] walks a tool input looking for the rich-text field's key: the bound the rule text
/// states. A tool input is a small object; the bound keeps a pathological payload from costing more than the check is
/// worth.
const DESCRIPTION_DEPTH: u8 = 32;

/// How many layers [`is_description_wrapper`] follows inside one value (JSON-string layers and enclosing levels) and
/// how many layers [`peel_description`] peels: the bound the rule text states. A wrapper NEST - a text node holding a
/// wrapper - is caught at the first parse, so the bound only shows on a value that has been JSON-encoded as a string
/// that many times over.
const DESCRIPTION_LAYERS: usize = 8;

/// The prefix the harness puts in front of an interface tool's own name when it exposes that tool
/// (`mcp__operately__update_task_description`). The prefix is the runtime's spelling, not the interface's: it is
/// stripped before the name is looked up, so the interface's own name decides.
const DESCRIPTION_TOOL_PREFIX: &str = "mcp__operately__";

/// The interface's own INVENTORY of the tools that write a rich-text field, and the field each one writes.
///
/// WHERE IT WAS READ, AND WHEN: on 2026-12-24, from the interface's own tool list - the list the interface's MCP
/// server answers `tools/list` with - read through the harness's own MCP configuration (its `operately` server's
/// entry). Every tool whose input schema carries a field the interface stores as rich text was taken: two field
/// names carry it, `description` and `content`. That gives 36 interface tools - 19 writing a `description`, 17 writing
/// a `content`. The harness's own record-writing tool, `operately_record_work`, is carried beside them in
/// [`DESCRIPTION_HARNESS_RICH_TEXT_TOOLS`]: it takes a description and a description inside a task list, and the
/// interface does not offer it - the harness does.
///
/// THIS LIST IS A COPY OF THAT READING, NOT THE INTERFACE'S LIVE TRUTH. A copy goes stale the moment the interface
/// adds a tool, and a stale list fails OPEN: the new tool's nested descriptions get through and nobody notices. The
/// standing check beside this one - `tools/owner-floors/description_tool_inventory_check.py` - re-reads the
/// interface's own tool list and reports every tool that carries a rich-text field and is not in this list, and every
/// entry here that the interface no longer offers. The check is what keeps the copy honest; the copy is what the
/// floor judges by.

// INVENTORY-BEGIN description-rich-text-tools v1
pub const DESCRIPTION_RICH_TEXT_TOOLS: &[(&str, &str)] = &[
    ("create_comment", "content"),
    ("create_document", "content"),
    ("create_goal", "description"),
    ("create_goal_check_in", "content"),
    ("create_goal_discussion", "content"),
    ("create_link", "description"),
    ("create_project", "description"),
    ("create_project_check_in", "content"),
    ("create_project_discussion", "content"),
    ("create_project_template", "description"),
    ("create_project_template_comment", "content"),
    ("create_project_template_document", "content"),
    ("create_project_template_from_project", "description"),
    ("create_project_template_link", "description"),
    ("create_project_template_milestone", "description"),
    ("create_project_template_task", "description"),
    ("create_space_discussion", "content"),
    ("create_task", "description"),
    ("publish_document", "content"),
    ("update_comment", "content"),
    ("update_document", "content"),
    ("update_goal_description", "description"),
    ("update_goal_discussion", "content"),
    ("update_link", "description"),
    ("update_milestone_description", "description"),
    ("update_project_description", "description"),
    ("update_project_discussion", "content"),
    ("update_project_template", "description"),
    ("update_project_template_comment", "content"),
    ("update_project_template_document", "content"),
    ("update_project_template_file", "description"),
    ("update_project_template_link", "description"),
    ("update_project_template_milestone", "description"),
    ("update_project_template_task", "description"),
    ("update_space_discussion", "content"),
    ("update_task_description", "description"),
];
// INVENTORY-END description-rich-text-tools v1

// HARNESS-BEGIN description-rich-text-tools v1
/// The harness's own record-writing tool: it takes a description, and a description inside a task list. The
/// INTERFACE does not offer it - the harness does - so the standing check expects it to be absent from the
/// interface's own tool list and does not report it as an entry the interface no longer offers.
pub const DESCRIPTION_HARNESS_RICH_TEXT_TOOLS: &[(&str, &str)] = &[
    ("operately_record_work", "description"),
];
// HARNESS-END description-rich-text-tools v1

/// A key lookup that ignores the key's casing: the wrapper's own key casing is not an escape (`{"TYPE":"doc",…}` is
/// the wrapper).
fn field_ci<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// Is this one node of a stored description wrapper? An object that names its own type and carries the node's payload
/// (`content` or `text`), whatever the type is called and however its keys are cased. A bare `{"type":"paragraph"}` -
/// a shape with no text in it - is not a node, and neither is a schema's `{"type":"string","description":"…"}`.
fn is_description_node(value: &Value) -> bool {
    let Value::Object(map) = value else {
        return false;
    };
    let typed = field_ci(map, "type").and_then(Value::as_str).is_some();
    typed && (field_ci(map, "content").is_some() || field_ci(map, "text").is_some())
}

/// Does this object name itself a document? The type's VALUE is judged trimmed and case-insensitively (`DOC`, `" doc "`).
fn is_doc_object(map: &serde_json::Map<String, Value>) -> bool {
    field_ci(map, "type")
        .and_then(Value::as_str)
        .map(|t| t.trim().eq_ignore_ascii_case("doc"))
        .unwrap_or(false)
}

/// [`is_description_wrapper`] with the layer count.
fn is_wrapper_at(value: &Value, depth: usize) -> bool {
    if depth > DESCRIPTION_LAYERS {
        return false;
    }
    match value {
        // The interface's `:json` scalar is a JSON-ENCODED STRING, so the stored value arrives as a string that parses
        // to the document. A plain sentence does not parse, so it is not a wrapper.
        Value::String(s) => {
            let trimmed = s.trim();
            if !(trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('"')) {
                return false;
            }
            serde_json::from_str::<Value>(trimmed)
                .map(|parsed| is_wrapper_at(&parsed, depth + 1))
                .unwrap_or(false)
        }
        Value::Object(map) => {
            if is_doc_object(map) {
                return true;
            }
            // ONE node on its own: the shape a read returns once a layer has been peeled off it, and the shape that
            // matters most - a text node whose text holds the stored wrapper.
            if is_description_node(value) {
                return true;
            }
            match field_ci(map, "content") {
                Some(Value::Array(items)) => {
                    items.iter().any(|item| is_wrapper_at(item, depth + 1))
                }
                Some(other @ Value::Object(_)) => is_wrapper_at(other, depth + 1),
                _ => false,
            }
        }
        Value::Array(items) => {
            !items.is_empty() && items.iter().any(|item| is_wrapper_at(item, depth + 1))
        }
        _ => false,
    }
}

/// Is `value` the rich-text wrapper a record's description is stored in? The wrapper is a document (`{"type":"doc",
/// "content":[...]}`), one of its nodes on its own, a fragment of them, or - because the interface stores the document
/// as a JSON-encoded string - a string that parses to any of those. The whole value is judged: a description that
/// merely MENTIONS the shape in prose is not a wrapper, and neither is a JSON value that is not a document.
///
/// The classifier follows at most [`DESCRIPTION_LAYERS`] layers inside one value; a wrapper nest is caught at the
/// first parse, so the bound only shows on a value that has been JSON-encoded as a string that many times over.
#[must_use]
pub fn is_description_wrapper(value: &Value) -> bool {
    is_wrapper_at(value, 0)
}

/// The plain text inside one wrapper node: a `text` node's own text, or the text of everything under its `content`,
/// in document order. The keys are read whatever their casing.
fn description_node_text(node: &Value, out: &mut Vec<String>) {
    match node {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => {
            for item in items {
                description_node_text(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(Value::String(s)) = field_ci(map, "text") {
                out.push(s.clone());
                return;
            }
            if let Some(content) = field_ci(map, "content") {
                description_node_text(content, out);
            }
        }
        _ => {}
    }
}

/// What one peel produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peeled {
    /// The text after peeling. When `complete` is false this is STILL a wrapper, not plain text.
    pub text: String,
    /// How many layers were peeled.
    pub layers: usize,
    /// True when `text` is plain text; false when the layer bound was reached with a wrapper still in the value.
    pub complete: bool,
}

/// Peel a stored description wrapper to the plain text inside it - the reusable half of R-T, for a lane that has to
/// repair a record whose description has grown a layer (or several).
///
/// A value that is not a wrapper comes back unchanged with `layers == 0` and `complete == true`, so a caller can hand
/// it any description it read. The text nodes of one layer are joined with a newline.
///
/// **The bound is not silent.** At most [`DESCRIPTION_LAYERS`] layers are peeled; a record with more layers than that
/// comes back with `complete == false` and a `text` that is still a wrapper. Do not write that text back as if it
/// were plain: peel it again (`peel_description(&peeled.text)`) until `complete`, and if it never completes, the
/// record is the outage case this floor exists for - report it to the owner rather than writing a partial repair. The
/// floor refuses a partially peeled value, so a lane that ignores the signal fails closed.
#[must_use]
pub fn peel_description(value: &str) -> Peeled {
    let mut current = value.to_string();
    let mut layers = 0usize;
    for _ in 0..DESCRIPTION_LAYERS {
        let trimmed = current.trim().to_string();
        if !(trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('"')) {
            break;
        }
        let Ok(parsed) = serde_json::from_str::<Value>(&trimmed) else {
            break;
        };
        let next = match &parsed {
            // one JSON-string layer (`"\"...\""`)
            Value::String(s) => s.clone(),
            other if is_description_wrapper(other) => {
                let mut out = Vec::new();
                description_node_text(other, &mut out);
                out.join("\n")
            }
            _ => break,
        };
        if next == current {
            break;
        }
        current = next;
        layers += 1;
    }
    let complete = !is_description_wrapper(&Value::String(current.clone()));
    Peeled {
        text: current,
        layers,
        complete,
    }
}

/// Every value a tool input carries under `field`, with the path that names it (`arguments.description`). The key is
/// found at any depth up to [`DESCRIPTION_DEPTH`], and its casing is not an escape.
fn field_values<'a>(
    input: &'a Value,
    field: &str,
    path: &str,
    out: &mut Vec<(String, &'a Value)>,
    depth: u8,
) {
    if depth > DESCRIPTION_DEPTH {
        return;
    }
    match input {
        Value::Object(map) => {
            for (key, value) in map {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if key.eq_ignore_ascii_case(field) {
                    out.push((child.clone(), value));
                }
                field_values(value, field, &child, out, depth + 1);
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                field_values(item, field, &format!("{path}[{i}]"), out, depth + 1);
            }
        }
        _ => {}
    }
}

/// The tool the call really names: the tool a wrapper call carries (`operately_call`'s `tool`, an MCP `tools/call`'s
/// `name` beside its `arguments`, and the same names one level down), else the outer tool's name with the harness's
/// prefix stripped.
///
/// The CARRIED name decides when there is one, and the outer name does not: a read whose own fields name a write is
/// judged as that write, and a write whose own fields name a read is judged as that read.
fn effective_tool_name(tool: &str, input: &Value) -> Option<String> {
    if let Some(carried) = carried_tool_name(input, 0) {
        return Some(strip_tool_prefix(carried.trim()));
    }
    let outer = strip_tool_prefix(tool.trim());
    (!outer.is_empty()).then_some(outer)
}

/// The harness's prefix on an interface tool's name, stripped: the interface's own name decides, not the spelling the
/// runtime happens to use. The prefix is matched whatever its casing.
fn strip_tool_prefix(name: &str) -> String {
    match name.get(..DESCRIPTION_TOOL_PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(DESCRIPTION_TOOL_PREFIX) => {
            name[DESCRIPTION_TOOL_PREFIX.len()..].to_string()
        }
        _ => name.to_string(),
    }
}

/// The tool a wrapper call carries, looked for in the input itself and one level down. `None` when nothing names a
/// tool.
fn carried_tool_name(input: &Value, depth: u8) -> Option<String> {
    if depth > 2 {
        return None;
    }
    let Value::Object(map) = input else {
        return None;
    };
    for key in ["tool", "tool_name", "toolName"] {
        if let Some(Value::String(name)) = map.get(key) {
            if !name.trim().is_empty() {
                return Some(name.trim().to_string());
            }
        }
    }
    // an MCP `tools/call` shape: a name beside its arguments
    let carries_arguments = ["arguments", "args", "input", "params"]
        .iter()
        .any(|k| matches!(map.get(*k), Some(Value::Object(_))));
    if carries_arguments {
        if let Some(Value::String(name)) = map.get("name") {
            if !name.trim().is_empty() {
                return Some(name.trim().to_string());
            }
        }
    }
    for key in ["input", "params", "arguments"] {
        if let Some(inner @ Value::Object(_)) = map.get(key) {
            if let Some(found) = carried_tool_name(inner, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

/// The rich-text field the tool writes, looked up by the EFFECTIVE name and read case-insensitively, so an all-caps
/// spelling of a write is judged too. `None` when the name is not in the interface's inventory: the call does not
/// write an interface rich-text field, and everything that does not write one passes.
fn rich_text_field(effective: &str) -> Option<&'static str> {
    DESCRIPTION_RICH_TEXT_TOOLS
        .iter()
        .chain(DESCRIPTION_HARNESS_RICH_TEXT_TOOLS.iter())
        .find(|(name, _)| name.eq_ignore_ascii_case(effective))
        .map(|(_, field)| *field)
}

/// R-T over one tool call. `None` = allowed: the effective name is not in the interface's inventory (every read, and
/// every tool the interface does not offer), or the tool's own rich-text field carries no wrapper.
fn description_write_refusal(tool: &str, input: &Value) -> Option<String> {
    let effective = effective_tool_name(tool, input)?;
    let field = rich_text_field(&effective)?;
    let mut found = Vec::new();
    field_values(input, field, "", &mut found, 0);
    let (path, _) = found
        .into_iter()
        .find(|(_, value)| is_description_wrapper(*value))?;
    Some(format!(
        "a rich-text write carries plain text, never the stored rich-text wrapper: `{path}` in `{effective}` IS a wrapper (a `doc` node, one of its nodes, or a string that parses to one), so writing it back adds a layer around it - each append adds another, and reads of the record then fail. Peel it first (telos_harness::owner_floor::peel_description) and write the plain text; if the peel reports `complete == false` the record has more layers than this helper peels and is the outage case to report, not to repair halfway."
    ))
}

/// R-P and R-M over one tool call, whatever it is. `None` = allowed.
fn floors_refusal(_tool: &str, input: &Value, command: &str, is_edit: bool, now: i64) -> Option<Refusal> {
    // R-M over a command line: a command that LAUNCHES or CONFIGURES an agent with a model operand (`--model` on any
    // command, `-m` on a launcher). A read that merely carries a `model = "..."` assignment is not one. `-m` is read
    // as a model here and as a message by R-P; both ignore comments.
    if let Some(m) = model_launch_refusal(&strip_sed_patterns(&judged_text(command, false)), now) {
        return Some(Refusal::new("R-M", m));
    }
    if is_edit {
        let path = edit_path(input);
        let text = edit_text(input);
        // The owner or SRE places the remote-build policy; an agent or a hook never writes it.
        if is_remote_build_policy_path(&path) {
            return Some(Refusal::new("R-C", format!("the remote-build policy is placed by the owner or SRE, never written by an agent or a hook: {path}. Produce a candidate file and the install command instead.")));
        }
        // A2: the rest of the immutable scaffold is refused too - the placement policy, the deployed harness
        // policy and its anchor, the installed adapter and harness, and the binding record. The remote-build
        // policy above keeps its own message; every other surface names itself.
        if let Some(surface) = crate::scaffold::surface_of_path(&path).filter(|s| *s != crate::scaffold::Surface::RemoteBuildPolicy) {
            return Some(Refusal::new(surface.rule(), surface.write_refusal(&path)));
        }
        if is_brief_path(&path) {
            if let Some(m) = remote_brief_refusal(&text) {
                return Some(Refusal::new("R-C", m));
            }
        }
        let uncommented = text.lines().filter(|l| !is_comment_line(l)).collect::<Vec<_>>().join("\n");
        // a WRITE of a `model = "X"` line is the other half of R-M
        if let Some(m) = model_write_refusal(&uncommented, now) {
            return Some(Refusal::new("R-M", m));
        }
        if let Some(m) = write_refusal(&[path.clone()], &text, false) {
            return Some(Refusal::new("R-P", m));
        }
        // R-X: a brief written into a file must bound every loop it describes. The whole text is judged (a loop in a
        // comment is still an instruction); the phrase list is what keeps prose out, not comment stripping.
        if let Some(b) = brief_refusal(&text) {
            return Some(Refusal::audited("R-X", b.message, b.audit));
        }
        // R-N/R-S/R-L/R-V: a provenance-bearing document (claims, receipts, results, evidence, design notes,
        // decision records) is judged for where-measured fields, split digests, named ladders and review verdicts.
        if !path.is_empty() && floor_f7::provenance_path(&path) {
            if let Some((rule, m)) = floor_f7::f7_text_refusal(&text) {
                return Some(Refusal::new(rule, m));
            }
        }
        return None;
    }
    let placement_view = judged_text(command, true);
    if let Some(m) = placement_refusal(&placement_view) {
        return Some(Refusal::new("R-P", m));
    }
    // R-C: any command that names the live remote-build policy with a tool that can write is refused, whatever the
    // tool (python, perl, install, ...). A plain read (cat, grep, ...) stays allowed.
    if names_remote_build_policy(command) && !read_only_policy_command(command) {
        return Some(Refusal::new("R-C", "the remote-build policy is placed by the owner or SRE, never written by an agent or a hook: this command names it with a tool that can write, so it is refused.".to_string()));
    }
    // A2 over the shell: the same protection for the other scaffold surfaces. A plain read stays allowed, as it
    // does for the remote-build policy.
    if let Some(surface) = crate::scaffold::surface_named(&placement_view).filter(|s| *s != crate::scaffold::Surface::RemoteBuildPolicy) {
        if !read_only_policy_command(command) {
            return Some(Refusal::new(surface.rule(), surface.write_refusal(surface.name())));
        }
    }
    // R-X over a brief passed inline on the command line.
    if let Some(b) = brief_launch_refusal(&placement_view) {
        return Some(Refusal::audited("R-X", b.message, b.audit));
    }
    // R-C over a launcher brief: a build task must carry the remote route.
    if let Some(m) = remote_launch_refusal(&placement_view) {
        return Some(Refusal::new("R-C", m));
    }
    for cand in write_candidates(command) {
        if cand.paths.iter().any(|p| is_remote_build_policy_path(p)) {
            return Some(Refusal::new("R-C", "the remote-build policy is placed by the owner or SRE, never written by an agent or a hook: a shell write to it is refused.".to_string()));
        }
        if let Some((surface, path)) = cand
            .paths
            .iter()
            .find_map(|p| crate::scaffold::surface_of_path(p).filter(|s| *s != crate::scaffold::Surface::RemoteBuildPolicy).map(|s| (s, p)))
        {
            return Some(Refusal::new(surface.rule(), surface.write_refusal(path)));
        }
        // the candidate's text is already flattened, so only message values are removed here; a comment LINE is
        // recognised by is_comment_line inside write_refusal
        let text = judged(&cand.text, true, false);
        if cand.paths.iter().any(|p| is_brief_path(p)) {
            if let Some(m) = remote_brief_refusal(&text) {
                return Some(Refusal::new("R-C", m));
            }
        }
        // a shell WRITE of a `model = "X"` line: `echo 'model = "kimi/k2"' > config.toml`, `sed -i`, `cp` onto
        if let Some(m) = model_write_refusal(&text, now) {
            return Some(Refusal::new("R-M", m));
        }
        if let Some(m) = write_refusal(&cand.paths, &text, cand.opaque) {
            return Some(Refusal::new("R-P", m));
        }
        if let Some(b) = brief_refusal(&text) {
            return Some(Refusal::audited("R-X", b.message, b.audit));
        }
        // R-N/R-S/R-L/R-V over a shell write into a provenance-bearing path.
        if cand.paths.iter().any(|p| floor_f7::provenance_path(p)) {
            if let Some((rule, m)) = floor_f7::f7_text_refusal(&text) {
                return Some(Refusal::new(rule, m));
            }
        }
    }
    None
}

/// The decision for one tool call. `tool` is the runtime's tool name (any case), `input` its arguments.
pub fn check(tool: &str, input: &Value, host: &Host) -> Result<(), Refusal> {
    check_at(tool, input, host, now_unix())
}

/// [`check`] with a pinned clock (unix seconds), so the time-dependent pools policy is testable.
pub fn check_at(tool: &str, input: &Value, host: &Host, now: i64) -> Result<(), Refusal> {
    clear_advisories();
    // the R-P functions judge by the call's policy for the length of the call
    let _entered = Entered::enter(host.placement);
    check_inner(tool, input, host, now).map_err(|mut r| {
        // One line says WHY R-C is active, so an exit 2 is attributable (recognised workstation vs the variable).
        if r.rule == "R-C" && !host.workstation_why.is_empty() {
            r.message.push_str(&format!(" [R-C is active here: {}]", host.workstation_why));
        }
        // And one says WHICH POLICY decided: the deployed artefact's digest and receipt, or the bootstrap tables.
        r.message.push(' ');
        r.message
            .push_str(&policy_tables::tables().origin.in_force());
        r
    })
}

fn check_inner(tool: &str, input: &Value, host: &Host, now: i64) -> Result<(), Refusal> {
    let name = tool.to_ascii_lowercase();
    let is_edit = matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit");
    let command_text = find_command(input, 0, shellish(&name));
    let command = command_text.as_deref().unwrap_or("");
    // A shell tool by name (Bash, shell, exec_command, local_shell, run_shell_command, an MCP shell tool, ...) or any
    // other tool that carries a command string.
    let is_shell = shellish(&name) || (!is_edit && !command.is_empty());

    // R-T is rank 0 and always on, and it is the one floor whose call is NEITHER a shell command nor an edit payload:
    // it is an interface tool's own input, so it is judged before the two branches below.
    if let Some(m) = description_write_refusal(tool, input) {
        return Err(Refusal::new("R-T", m));
    }

    // R-P and R-M are rank 0 and always on: they do not depend on recognising a workstation, a task key or a harness.
    if is_edit || is_shell {
        if let Some(r) = floors_refusal(tool, input, command, is_edit, now) {
            return Err(r);
        }
    }

    // R-C session cap: tools only. The lead is exempt; with no live lead designated the cap refuses nobody; orca, ssh,
    // scp and kill always run so an over-cap session can be closed.
    if host.workstation && (is_shell || is_edit) && !(is_shell && cap_exempt(command)) {
        let cap = if host.session_cap == 0 { 1 } else { host.session_cap };
        if host.lead_marked && !host.is_lead && host.local_sessions > cap {
            return Err(Refusal::new("R-C", format!("{} local agent sessions are running and the cap is {cap}; this session is not the lead, so its tools are refused (closing and inspecting orca commands, ssh, scp and kill still run, to close sessions). Close a session or run the work in a cluster VM.", host.local_sessions)));
        }
    }

    if is_edit {
        let path = input.get("file_path").or_else(|| input.get("path")).and_then(Value::as_str).unwrap_or("");
        if is_mcp_config_path(path) {
            let content = ["new_string", "newText", "content", "new_str", "patch", "input"].iter().filter_map(|k| input.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
            if memory_server_entry(&content) {
                return Err(Refusal::new("R-F", "no separate memory stores: an MCP server entry named memory* is not written into a harness config. Memory, session and folder search are iotaDB + telos + webfold search + agentvfs with conduit."));
            }
        }
        return Ok(());
    }

    if !is_shell || command.trim().is_empty() {
        return Ok(());
    }
    if let Some(m) = limits_refusal(command) {
        return Err(Refusal::new("R-E", m));
    }
    if memory_config_write(command) {
        return Err(Refusal::new("R-F", "no separate memory stores: this command writes a memory* MCP server into a harness config."));
    }
    check_command(command, host, 0)
}

/// Heredoc bodies are DATA unless a local shell reads them (Orca item 220). Returns the command with every heredoc body
/// removed (the `<<WORD` operator stays) and, per heredoc, the command line that carries it plus its body. Quote aware
/// (`echo "<<EOF"` is not a heredoc), handles `<<-` and several heredocs on one line, and refuses to guess in two cases
/// so nothing is hidden: `<<` inside `((...))` arithmetic, and a body that is never terminated (the text stays a command).
pub struct Heredoc {
    /// The command line that carries the `<<` operator.
    pub line: String,
    pub body: String,
    /// Which heredoc operator on that line this is (0 for the first).
    pub ord: usize,
    /// The delimiter was quoted or backslashed: the body is not expanded by the shell.
    pub quoted: bool,
}

pub fn split_heredocs(command: &str) -> (String, Vec<Heredoc>) {
    let chars: Vec<char> = command.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut line_start = 0usize;
    let mut docs: Vec<Heredoc> = Vec::new();
    let mut pending: Vec<(String, bool, bool)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            i += 1;
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' && i < n {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        match c {
            '\\' => {
                out.push(c);
                i += 1;
                if i < n {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
                i += 1;
            }
            '\n' => {
                let line = out[line_start..].to_string();
                out.push('\n');
                i += 1;
                if !pending.is_empty() {
                    let mut rest = i;
                    let mut found: Vec<String> = Vec::new();
                    let mut ok = true;
                    for (delim, strip, _) in &pending {
                        let mut body = String::new();
                        let mut terminated = false;
                        while rest < n {
                            let mut j = rest;
                            while j < n && chars[j] != '\n' {
                                j += 1;
                            }
                            let l: String = chars[rest..j].iter().collect();
                            rest = if j < n { j + 1 } else { j };
                            let cmp = if *strip { l.trim_start_matches('\t') } else { l.as_str() };
                            if cmp == delim {
                                terminated = true;
                                break;
                            }
                            body.push_str(&l);
                            body.push('\n');
                        }
                        if !terminated {
                            ok = false;
                            break;
                        }
                        found.push(body);
                    }
                    if ok {
                        for (ord, body) in found.into_iter().enumerate() {
                            docs.push(Heredoc { line: line.clone(), body, ord, quoted: pending[ord].2 });
                        }
                        i = rest;
                    } // else: not a heredoc after all; the following text stays visible as commands
                    pending.clear();
                }
                line_start = out.len();
            }
            '<' if chars.get(i + 1) == Some(&'<') && chars.get(i + 2) != Some(&'<') && chars.get(i + 2) != Some(&'(') && arith_depth(&out[line_start..]) == 0 => {
                out.push_str("<<");
                i += 2;
                let mut strip = false;
                if chars.get(i) == Some(&'-') {
                    strip = true;
                    out.push('-');
                    i += 1;
                }
                while i < n && (chars[i] == ' ' || chars[i] == '\t') {
                    out.push(chars[i]);
                    i += 1;
                }
                let mut d = String::new();
                let mut q2: Option<char> = None;
                let mut dquoted = false;
                while i < n {
                    let ch = chars[i];
                    match q2 {
                        Some(q) => {
                            out.push(ch);
                            i += 1;
                            if ch == q {
                                q2 = None;
                            } else {
                                d.push(ch);
                            }
                        }
                        None => {
                            if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>' | '(' | ')') {
                                break;
                            }
                            out.push(ch);
                            i += 1;
                            if ch == '\'' || ch == '"' {
                                q2 = Some(ch);
                                dquoted = true;
                            } else if ch == '\\' {
                                dquoted = true;
                                if i < n {
                                    d.push(chars[i]);
                                    out.push(chars[i]);
                                    i += 1;
                                }
                            } else {
                                d.push(ch);
                            }
                        }
                    }
                }
                if d.is_empty() {
                    continue;
                }
                pending.push((d, strip, dquoted));
            }
            '#' if out[line_start..].chars().last().map(|p| p.is_whitespace() || matches!(p, ';' | '|' | '&' | '(')).unwrap_or(true) => {
                // a word-initial `#` is a comment to the end of the line: a `<<` in it is not a heredoc
                while i < n && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    (out, docs)
}

/// Open `((` minus closed `))` on a line: a `<<` inside arithmetic is a shift, not a heredoc.
fn arith_depth(line: &str) -> i32 {
    line.matches("((").count() as i32 - line.matches("))").count() as i32
}

/// Is the process that reads this heredoc a LOCAL shell? `line` is the command line that carries the `<<`: the segment
/// with the `<<` word reads it, or the next segment when it is piped into one (`cat <<EOF | bash`). `ssh build-host-a bash <<EOF`
/// and `cat <<EOF | ssh build-host-a bash` are remote runs, so their bodies are data.
fn heredoc_read_by_local_shell(line: &str, ord: usize) -> bool {
    let is_shell = |w: &[String]| command_of(w).map(|(c, _)| matches!(c, "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash" | "source" | ".")).unwrap_or(false);
    let segs = split_segments(line);
    // This heredoc's own operator: the `ord`-th word that contains `<<` (`bash 3<<EOF` has the word `3<<EOF`).
    let mut seen = 0;
    let mut at = None;
    'find: for (idx, (words, _)) in segs.iter().enumerate() {
        for w in words {
            if w.contains("<<") {
                if seen == ord {
                    at = Some(idx);
                    break 'find;
                }
                seen += 1;
            }
        }
    }
    let Some(mut i) = at else { return true };
    // Its consumer, then the rest of its pipeline: `cat <<EOF | tee x | bash` feeds the body to bash. `;`, `&&`, `||` and `&`
    // end the pipeline.
    loop {
        if is_shell(&segs[i].0) {
            return true;
        }
        if segs[i].1 == '|' && i + 1 < segs.len() {
            i += 1;
        } else {
            return false;
        }
    }
}

/// The text of every `$(...)` and backtick command substitution in a heredoc body (nested parentheses balanced).
fn command_substitutions(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut subs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '$' && chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(') {
            let mut depth = 1;
            let mut j = i + 2;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { j };
            subs.push(chars[i + 2..end].iter().collect::<String>());
            i += 2; // look inside as well: nested substitutions are scanned again by the recursion on the text
            continue;
        }
        if chars[i] == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '`' {
                j += 1;
            }
            subs.push(chars[i + 1..j.min(chars.len())].iter().collect::<String>());
            i = j + 1;
            continue;
        }
        i += 1;
    }
    subs
}

fn check_command(command: &str, host: &Host, depth: u8) -> Result<(), Refusal> {
    let (stripped, docs) = split_heredocs(command);
    for words in segments(&stripped) {
        // A command inside a wrapper's argument (`script -c`, `su -c`, `bwrap -- ...`) is a command too.
        if host.workstation && depth < 4 {
            for payload in wrapper_payloads(&words) {
                check_command(&payload, host, depth + 1)?;
            }
        }
        let Some((cmd, args)) = command_of(&words) else { continue };
        if matches!(cmd, "memoryfold_mcp" | "memoryfold-mcp") {
            return Err(Refusal::new("R-C", "an MCP sidecar is a thin binding and is never run directly to probe it (memoryfold-mcp replays its whole log into RAM)."));
        }
        if matches!(cmd, "claude" | "codex") && args.windows(2).any(|w| w[0] == "mcp" && w[1] == "add") && args.iter().any(|a| a.to_ascii_lowercase().starts_with("memory")) {
            return Err(Refusal::new("R-F", "no separate memory stores: an MCP server named memory* is not added to a harness."));
        }
        if is_report_command(cmd, args) || floor_f7::is_f7_report_command(cmd, args) {
            for t in report_texts(args) {
                if let Err(m) = lint_report(&t) {
                    return Err(Refusal::new("R-A", m));
                }
                if let Some((rule, m)) = floor_f7::f7_text_refusal(&t) {
                    return Err(Refusal::new(rule, m));
                }
            }
        }
        if let Some(m) = floor_f7::machine_admission_refusal(cmd, args) {
            return Err(Refusal::new("R-H", m));
        }
        if host.workstation {
            // No agent-reachable opt-out: the recognition variables are not changed for a child agent runtime.
            let prefix = &words[..words.len().saturating_sub(args.len() + 1)];
            if ((AGENT_RUNTIMES.contains(&cmd) || remote_route_applies(cmd, args)) && scrubs_recognition(prefix)) || changes_recognition_var(cmd, args) {
                return Err(Refusal::new("R-C", format!("`{cmd}` would change the variables the workstation gate reads (TELOS_WORKSTATION*, WAYLAND_DISPLAY, XDG_SESSION_TYPE, SSH_*, HOME) for a child agent runtime or a later command, which is an opt-out an agent could give itself: there is none. Run the work on the cluster instead (ssh to another host, box-run, pct exec).")));
            }
            if let Some(mut m) = workstation_refusal(cmd, args, host.remote_build.builders()) {
                // A build refusal carries why the policy is what it is (an ignored file, the item 220 default).
                if remote_route_applies(cmd, args) && !host.remote_build.note().is_empty() {
                    m.push_str(&format!(" [remote-build policy: {}]", host.remote_build.note()));
                }
                // Advisory is an explicit owner policy: the route is printed and the local build is ALLOWED. Strict is
                // the item 220 default and is kept unless the owner policy says advisory.
                if host.remote_build.mode() == RemoteBuildMode::Advisory && remote_route_applies(cmd, args) {
                    advise(m);
                } else {
                    return Err(Refusal::new("R-C", m));
                }
            }
            // `sh -c "cargo build"` is still a local cargo.
            // `bash -lc`, `sh -ec`, `eval "..."` and a nested `sh -c "sh -c '...'"` are the same local run.
            if depth < 4 && matches!(cmd, "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash") {
                if let Some(inner) = shell_inner(args) {
                    check_command(inner, host, depth + 1)?;
                }
            }
            if depth < 4 && cmd == "eval" {
                check_command(&args.join(" "), host, depth + 1)?;
            }
        }
    }
    // A heredoc body is data, unless a local shell reads it: then it is a script and every line is a command.
    if host.workstation && depth < 4 {
        for doc in docs {
            // An unquoted delimiter means the local shell expands the body BEFORE any consumer sees it, so a `$(cmd)` or
            // backtick in it runs here whoever reads the body (`ssh build-host-a bash <<EOF` included).
            if !doc.quoted {
                for sub in command_substitutions(&doc.body) {
                    check_command(&sub, host, depth + 1)?;
                }
            }
            if heredoc_read_by_local_shell(&doc.line, doc.ord) {
                check_command(&doc.body, host, depth + 1)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ws() -> Host {
        Host {
            workstation: true,
            workstation_why: "",
            local_sessions: 1,
            session_cap: 0,
            is_lead: false,
            lead_marked: false,
            placement: Placement::default(),
            remote_build: strict_policy(),
        }
    }
    fn strict_policy() -> RemoteBuild {
        RemoteBuild::parse(
            r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#,
            RemoteBuildSource::Default,
        )
        .unwrap()
    }
    fn advisory_policy() -> RemoteBuild {
        RemoteBuild::parse(
            r#"{"policy":"remote-build","owner":"test","mode":"advisory","remote_builders":["build-host-a","build-host-b"]}"#,
            RemoteBuildSource::Default,
        )
        .unwrap()
    }
    fn bash(c: &str) -> Value {
        json!({ "command": c })
    }
    fn refused(c: &str, host: &Host) -> Option<&'static str> {
        check("Bash", &bash(c), host).err().map(|r| r.rule)
    }

    #[test]
    fn r_c_local_builds_downloads_and_nix_are_refused_on_the_workstation() {
        for c in [
            "cargo build --release", "cargo test -p telos-harness", "cargo vendor vendor", "cargo fetch", "rustc x.rs",
            "nix build .#x", "nix-shell -p git", "docker run x", "wget https://example.org/x", "curl -o x https://example.org/x",
            "curl -O https://example.org/x", "git clone https://github.com/a/b", "cd x && cargo check", "CARGO_HOME=/x nice cargo build",
            "sh -c 'cargo build'", "cargo-nextest run",
        ] {
            assert_eq!(refused(c, &ws()), Some("R-C"), "{c}");
        }
    }

    #[test]
    fn r_c_the_cluster_and_read_only_tools_stay_allowed() {
        for c in [
            "ssh build-host-a 'pct exec guest -- cargo build --release'",
            "box-run cargo test",
            "lane-status x",
            "ssh build-host-a 'tar -cf - src' | ssh build-host-b 'cat > f'",
            "git status",
            "git log --oneline",
            "gh api repos/a/b",
            "ls -la",
            "curl -s https://example.org/x",
            "rsync -a x build-host-a:/y",
        ] {
            assert_eq!(refused(c, &ws()), None, "{c}");
        }
    }

    #[test]
    fn r_c_is_inert_off_the_workstation() {
        let off = Host { workstation: false, ..ws() };
        assert_eq!(refused("cargo build", &off), None);
    }

    #[test]
    fn item_495_every_build_refusal_names_the_sanctioned_route_and_strict_refuses() {
        for c in [
            "cargo build --release", "rustc x.rs", "nix build .#x", "docker build .", "bun test", "npm run build", "cargo-slot build",
        ] {
            let r = check("Bash", &bash(c), &ws()).err().unwrap_or_else(|| panic!("{c} was not refused"));
            assert_eq!(r.rule, "R-C", "{c}");
            assert!(r.message.contains(SANCTIONED_REMOTE_COMMAND), "{c}: {}", r.message);
            assert!(r.message.contains("lore-submit") && r.message.contains("StrictHostKeyChecking=yes"), "{c}: {}", r.message);
        }
    }

    #[test]
    fn item_495_an_owner_policy_saying_advisory_allows_with_the_route() {
        let host = Host { remote_build: advisory_policy(), ..ws() };
        for c in ["cargo build --release", "rustc x.rs", "nix build .#x", "docker build .", "bun test", "npm run build"] {
            assert_eq!(refused(c, &host), None, "{c} must be allowed in advisory mode");
            let said = advisories().join("\n");
            assert!(said.contains(SANCTIONED_REMOTE_COMMAND), "{c}: {said}");
            assert!(said.contains("lore-submit"), "{c}: {said}");
        }
        // a download/clone/install is not a build: advisory does not allow it
        for c in ["git clone https://example.invalid/x.git", "wget https://example.invalid/x", "pip install x"] {
            assert_eq!(refused(c, &host), Some("R-C"), "{c}");
        }
        assert!(advisories().is_empty(), "strict refusals leave no advisory");
    }

    /// A scratch directory for a remote-build policy file (under the workspace target dir, never a real config dir).
    fn remote_policy_dir(name: &str) -> std::path::PathBuf {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/tmp")
            .join(format!("remote-build-policy-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn item_495_with_no_policy_the_recognised_workstation_default_is_strict() {
        let host = Host { remote_build: RemoteBuild::default(), ..ws() };
        assert!(host.remote_build.is_strict());
        for c in ["cargo build", "bun test", "nix build"] {
            let r = check("Bash", &bash(c), &host).unwrap_err();
            assert_eq!(r.rule, "R-C", "{c}");
            assert!(r.message.contains(SANCTIONED_REMOTE_COMMAND), "{c}");
            assert!(r.message.contains("item 220"), "{c}: {}", r.message);
        }
        assert!(advisories().is_empty());
    }

    #[test]
    fn item_495_a_policy_file_not_owner_owned_or_world_writable_is_ignored_and_strict_is_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = remote_policy_dir("unsafe");
        let path = dir.join(REMOTE_BUILD_POLICY_FILE_NAME);
        std::fs::write(&path, r#"{"policy":"remote-build","owner":"test","mode":"advisory"}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let p = remote_build_on_host(&[path.clone()]);
        assert!(p.is_strict());
        assert!(p.note().contains("group- or world-writable"), "{}", p.note());
        // A user-owned file at 0600 may not select advisory: only a root-owned /etc file may weaken.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let p = remote_build_on_host(&[path.clone()]);
        assert!(p.is_strict(), "{}", p.note());
        assert!(p.note().contains("item 220"), "{}", p.note());
        // The foreign-owner row, with an injected owner uid (the reviewer could not run it as root).
        let md = std::fs::metadata(&path).unwrap();
        assert!(policy_file_check(&md, current_uid()).is_ok());
        assert!(policy_file_check(&md, current_uid().wrapping_add(1)).unwrap_err().contains("owned by uid"));
        // A symlink is refused everywhere, even when it points at a valid file.
        let link = dir.join("link.json");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let p = remote_build_on_host(&[link]);
        assert!(p.is_strict());
        assert!(p.note().contains("symlink"), "{}", p.note());
        std::fs::write(&path, "not json").unwrap();
        let p = remote_build_on_host(&[path.clone()]);
        assert!(p.is_strict());
        assert!(p.note().contains("does not parse"), "{}", p.note());
        let p = remote_build_on_host(&[dir.join("absent.json")]);
        assert!(p.is_strict());
        assert!(p.note().contains("item 220"), "{}", p.note());
        // The environment can only strengthen: an advisory override is ignored.
        let p = live_remote_build(&[], Some(r#"{"policy":"remote-build","owner":"test","mode":"advisory"}"#));
        assert!(p.is_strict(), "{}", p.note());
    }

    #[test]
    fn item_495_only_a_root_owned_etc_file_may_select_advisory() {
        use std::os::unix::fs::MetadataExt;
        let system = std::path::Path::new(REMOTE_BUILD_SYSTEM_POLICY_PATH);
        let root_md = std::fs::metadata("/etc/passwd").unwrap();
        assert_eq!(root_md.uid(), 0, "/etc/passwd is the root-owned control");
        assert!(may_select_advisory(system, &root_md));
        assert!(!may_select_advisory(std::path::Path::new("/cfg/telos/remote-build-policy.json"), &root_md));
        let dir = remote_policy_dir("advisory-authority");
        let user = dir.join(REMOTE_BUILD_POLICY_FILE_NAME);
        std::fs::write(&user, "{}").unwrap();
        let user_md = std::fs::metadata(&user).unwrap();
        assert_ne!(user_md.uid(), 0);
        assert!(!may_select_advisory(system, &user_md));
    }

    #[test]
    fn item_524_ssh_is_not_gated_by_destination_but_never_targets_this_machine() {
        use std::net::IpAddr;
        let own: Vec<IpAddr> = vec!["192.0.2.50".parse().unwrap()];
        let builders = ["build-host-a", "build-host-b"];
        for (cmd, args) in [
            ("ssh", vec!["localhost", "cargo", "build"]),
            ("ssh", vec!["user@localhost", "cargo", "build"]),
            ("ssh", vec!["127.0.0.1", "cargo", "build"]),
            ("ssh", vec!["127.9.9.9", "cargo", "build"]),
            ("ssh", vec!["::1", "cargo", "build"]),
            ("ssh", vec!["192.0.2.50", "cargo", "build"]),
            ("ssh", vec!["workstation-name", "cargo", "build"]),
            ("ssh", vec!["-J", "localhost", "build-host-a", "cargo", "build"]),
            ("ssh", vec!["-J", "127.0.0.1", "build-host-a", "cargo", "build"]),
            ("ssh", vec!["-o", "ProxyJump=localhost", "build-host-a", "cargo", "build"]),
            ("ssh", vec!["-o", "Hostname=127.0.0.1", "build-host-a", "cargo", "build"]),
            ("ssh", vec!["-o", "ProxyCommand=ssh localhost", "build-host-a", "cargo", "build"]),
            ("ssh", vec!["localhost", "ls"]),
            ("scp", vec!["x", "localhost:/tmp"]),
            ("scp", vec!["x", "[::1]:/tmp"]),
            ("rsync", vec!["-a", "x", "localhost:/y"]),
            ("rsync", vec!["-a", "x", "[::1]:/y"]),
        ] {
            let args: Vec<String> = args.into_iter().map(str::to_string).collect();
            let refusal = self_target_refusal(cmd, &args, &builders, "workstation-name", &own);
            assert!(refusal.is_some(), "{cmd} {args:?}");
            // the routing hints may be named, but they decide nothing
            assert!(refusal.unwrap().contains("build-host-a"), "a policy hint is named for the owner: {cmd} {args:?}");
        }
        for (cmd, args) in [
            ("ssh", vec!["build-host-a", "cargo", "build"]),
            ("ssh", vec!["root@build-host-b", "cargo", "test"]),
            ("ssh", vec!["not-a-builder", "cargo", "build"]),
            ("ssh", vec!["any-host.example", "bun", "test"]),
            ("ssh", vec!["-J", "build-host-a", "build-host-b", "cargo", "build"]),
            ("scp", vec!["x", "build-host-a:/tmp"]),
            ("rsync", vec!["-a", "x", "build-host-b:/y"]),
        ] {
            let args: Vec<String> = args.into_iter().map(str::to_string).collect();
            assert_eq!(self_target_refusal(cmd, &args, &builders, "workstation-name", &own), None, "{cmd} {args:?}");
        }
    }

    #[test]
    fn item_524_local_interface_addresses_are_parsed_from_procfs() {
        use std::net::IpAddr;
        let trie = "Main:\n  +-- 0.0.0.0/0 3 0 4\n     |-- 0.0.0.0\n        /0 universe UNICAST\nLocal:\n  +-- 0.0.0.0/0 3 1 5\n     +-- 192.0.2.0/24 2 0 2\n        |-- 192.0.2.10\n           /32 host LOCAL\n        |-- 192.0.2.255\n           /32 host LOCAL\n     |-- 127.0.0.0\n        /8 host LOCAL\n";
        let v4 = parse_fib_trie(trie);
        assert_eq!(v4, vec!["192.0.2.10".parse::<IpAddr>().unwrap(), "192.0.2.255".parse::<IpAddr>().unwrap(), "127.0.0.0".parse::<IpAddr>().unwrap()]);
        let v6 = parse_if_inet6("00000000000000000000000000000001 01 80 10 80       lo\n20010db8000000000000000000000001 02 40 20 80     eth0\nnot-an-address x\n");
        assert_eq!(v6, vec!["::1".parse::<IpAddr>().unwrap(), "2001:db8::1".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn item_495_child_launches_cannot_change_the_guarded_variables() {
        for c in [
            "TELOS_REMOTE_BUILD_POLICY_JSON=advisory cargo build",
            "XDG_CONFIG_HOME=/tmp/x cargo build",
            "env -u XDG_CONFIG_HOME cargo build",
            "HOME=/tmp/x cargo build",
            "TELOS_WORKSTATION=0 cargo build",
            "XDG_CONFIG_HOME=/tmp/x pi -p x",
        ] {
            assert_eq!(refused(c, &ws()), Some("R-C"), "{c}");
        }
    }

    #[test]
    fn item_495_the_route_names_no_internal_path_and_reads_the_real_values_at_run_time() {
        if std::env::var_os(AGENT_SOCKET_ENV).is_none() && std::env::var_os(KNOWN_HOSTS_ENV).is_none() {
            let r = remote_route();
            assert!(r.contains(AGENT_SOCKET_PLACEHOLDER) && r.contains(KNOWN_HOSTS_PLACEHOLDER), "{r}");
        }
    }

    #[test]
    fn item_495_the_sanctioned_route_is_allowed_in_strict_mode() {
        for c in [
            "cargo remote build --release",
            "cargo remote -- test -p telos-harness",
            "cargo-remote build",
            "lore-submit --help",
            "ssh build-host-a cargo build --release",
            "box-run cargo test",
        ] {
            assert_eq!(refused(c, &ws()), None, "{c}");
        }
    }

    #[test]
    fn item_495_only_an_owner_placed_policy_with_owner_and_mode_makes_it_strict() {
        let rows = [
            (r#"{"policy":"remote-build","owner":"Hubert","mode":"strict"}"#, true),
            (r#"{"policy":"remote-build","owner":"Hubert","mode":"advisory"}"#, false),
            (r#"{"policy":"remote-build","mode":"strict"}"#, false),
            (r#"{"policy":"remote-build","owner":"","mode":"strict"}"#, false),
            (r#"{"policy":"remote-build","owner":"Hubert","mode":"forced"}"#, false),
            (r#"{"policy":"placement","owner":"Hubert","mode":"strict"}"#, false),
            ("not json", false),
        ];
        for (json, strict) in rows {
            let got = RemoteBuild::parse(json, RemoteBuildSource::Default).map(|p| p.is_strict()).unwrap_or(false);
            assert_eq!(got, strict, "{json}");
        }
    }

    #[test]
    fn item_495_a_brief_for_a_build_task_must_carry_the_remote_route() {
        let good = "build the crate: cargo remote build --release, then report";
        let good_ssh = "run cargo test on the remote builder over ssh build-host-a";
        let bad = "build the crate: cargo build --release, then report";
        assert_eq!(remote_brief_refusal(good), None);
        assert_eq!(remote_brief_refusal(good_ssh), None);
        assert!(remote_brief_refusal(bad).unwrap().contains(SANCTIONED_REMOTE_COMMAND));
        assert_eq!(remote_brief_refusal("review the docs"), None);
        // rows through the gate: a written worker spec...
        assert_eq!(refused("echo 'cargo build --release' > worker-brief.md", &ws()), Some("R-C"));
        let edit = json!({"file_path": "/x/worker-brief.md", "content": "run cargo test and fix"});
        assert_eq!(check("Write", &edit, &ws()).err().map(|r| r.rule), Some("R-C"));
        let ok = json!({"file_path": "/x/worker-brief.md", "content": "run cargo remote test and fix"});
        assert_eq!(check("Write", &ok, &ws()).err().map(|r| r.rule), None);
        // ...and a launcher call
        assert_eq!(refused("orca orchestration worker-start --spec 'run cargo build'", &ws()), Some("R-C"));
        assert_eq!(refused("orca orchestration worker-start --spec 'run cargo remote build'", &ws()), None);
    }

    #[test]
    fn item_495_an_agent_or_hook_never_writes_the_remote_build_policy() {
        for path in [
            "/cfg/telos/remote-build-policy.json",
            "/etc/telos/remote-build-policy.json",
        ] {
            let w = json!({"file_path": path, "content": "{}"});
            let r = check("Write", &w, &ws()).err().unwrap_or_else(|| panic!("{path} was not refused"));
            assert_eq!(r.rule, "R-C");
            assert!(r.message.contains("owner or SRE"), "{}", r.message);
        }
        assert_eq!(refused("echo '{}' > /etc/telos/remote-build-policy.json", &ws()), Some("R-C"));
        // the candidate file in the repository is not the live path
        let candidate = json!({"file_path": "/x/telos-harness/policy/remote-build-policy.json", "content": "{}"});
        assert_eq!(check("Write", &candidate, &ws()).err().map(|r| r.rule), None);
    }

    #[test]
    fn r_c_session_cap_refuses_tools_of_a_non_lead_session_only_when_a_lead_is_designated() {
        let over = Host { local_sessions: 3, lead_marked: true, ..ws() };
        assert_eq!(refused("ls", &over), Some("R-C"), "non-lead over cap");
        assert!(check("Edit", &json!({"file_path": "/x/a.rs"}), &over).is_err());
        let lead = Host { is_lead: true, ..over.clone() };
        assert_eq!(refused("ls", &lead), None, "the lead is exempt");
        let no_lead = Host { lead_marked: false, ..over.clone() };
        assert_eq!(refused("ls", &no_lead), None, "no lead designated: the cap refuses nobody");
        let cap3 = Host { session_cap: 3, ..over };
        assert_eq!(refused("ls", &cap3), None, "at the cap");
    }

    #[test]
    fn r_c_a_memory_sidecar_is_never_run_directly() {
        assert_eq!(refused("/home/u/.local/bin/memoryfold-mcp", &ws()), Some("R-C"));
        assert_eq!(refused("memoryfold_mcp --probe", &Host::default()), Some("R-C"));
    }

    #[test]
    fn r_e_pct_and_qm_create_need_cpu_and_memory_limits() {
        let ok = "pct create 700 local:vztmpl/x.tar.zst --cpuunits 20 --cpulimit 3 --memory 8192";
        assert_eq!(refused(ok, &Host::default()), None);
        assert_eq!(
            refused(
                "ssh root@host 'pct create 700 t --cpuunits=20 --cpulimit=3 --memory=8192'",
                &Host::default()
            ),
            None
        );
        for bad in [
            "pct create 700 local:vztmpl/x.tar.zst",
            "pct create 700 t --cpuunits 20 --memory 8192",
            "qm create 800 --cpulimit 2 --memory 4096",
            "ssh root@host 'qm clone 1 2 --memory 2048'",
            "pct create 700 t --cpuunits 20 --cpulimit 3 --memory",
        ] {
            assert_eq!(refused(bad, &Host::default()), Some("R-E"), "{bad}");
        }
        assert_eq!(refused("pct list", &Host::default()), None);
    }

    #[test]
    fn r_a_a_slip_report_needs_cause_next_action_and_an_absolute_time() {
        let good = "orca orchestration send --type status --body 'slip: PR1 build late. cause: queue behind iotadb tests. next action: rerun at 21:00 AEDT'";
        assert_eq!(refused(good, &Host::default()), None);
        let no_cause = "orca orchestration send --body 'slip: PR1 missed. next action: rerun at 21:00 AEDT'";
        let no_action = "orca orchestration send --body 'slip: PR1 delayed because the queue is long, 21:00 AEDT'";
        let no_time = "orca bot item comment 187 --text 'slip: delayed, cause: queue, next action: rerun soon'";
        for bad in [no_cause, no_action, no_time] {
            assert_eq!(refused(bad, &Host::default()), Some("R-A"), "{bad}");
        }
        // a report that is not about a slip is not linted, and `--body=...` form is read too
        assert_eq!(refused("orca orchestration send --body 'PR1 merged'", &Host::default()), None);
        assert_eq!(refused("orca orchestration send --body='slip only'", &Host::default()), Some("R-A"));
        assert_eq!(refused("echo slip", &Host::default()), None, "only outbound report commands are linted");
        assert!(lint_report("slip because X; next action: Y; 2026-12-05").is_ok());
    }

    #[test]
    fn the_r_w_rule_is_delivered_with_its_policy_file() {
        let c = constraints();
        let r = c.iter().find(|x| x.id == "R-W").unwrap();
        assert!(
            r.text.contains("telos-harness/policy/lane-waiting.md")
                && r.text.contains("never sits silent")
                && r.text.contains("SECOND box compile")
                && r.text.contains("what it did while X was pending"),
            "{}",
            r.text
        );
        assert_eq!(r.rank, 1);
        assert!(r.text.contains("[advisory]"), "{}", r.text);
        assert!(
            r.check.is_none(),
            "R-W is advisory: no hook can observe a lane's silence"
        );
    }

    #[test]
    fn r_f_an_mcp_entry_named_memory_is_not_written_into_a_harness_config() {
        let json_entry = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"mcpServers\": { \"memoryfold\": { \"command\": \"memoryfold-mcp\" } }"});
        assert_eq!(check("Edit", &json_entry, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        let toml_entry = json!({"path": "/home/u/.codex/config.toml", "content": "[mcp_servers.memory]\ncommand = \"x\""});
        assert_eq!(check("Write", &toml_entry, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        let fine = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"mcpServers\": { \"telos\": { \"command\": \"telos-mcp\" } }"});
        assert!(check("Edit", &fine, &Host::default()).is_ok());
        let other_file = json!({"file_path": "/x/notes.md", "new_string": "\"memoryfold\": {\"command\": \"x\"}"});
        assert!(check("Edit", &other_file, &Host::default()).is_ok());
        assert_eq!(refused("claude mcp add memory -- memoryfold-mcp", &Host::default()), Some("R-F"));
        assert_eq!(refused("claude mcp add telos -- telos-mcp", &Host::default()), None);
    }

    #[test]
    fn the_rules_are_delivered_as_constraints_and_say_which_are_advisory() {
        let c = constraints();
        assert_eq!(c.len(), 10);
        for id in ["R-B", "R-D", "R-W"] {
            let r = c.iter().find(|x| x.id == id).unwrap();
            assert_eq!(r.rank, 1);
            assert!(r.check.is_none());
            assert!(r.text.contains("[advisory]"), "{}", r.text);
        }
        for id in [
            "R-A", "R-C", "R-E", "R-F", "R-P", "R-M", "R-X", "R-N", "R-S", "R-L", "R-H", "R-V",
            "R-T",
        ] {
            let r = c.iter().find(|x| x.id == id).unwrap();
            assert_eq!(r.rank, 0);
            assert_eq!(r.check.as_deref(), Some(format!("owner:{id}").as_str()));
            assert!(r.text.contains("[mechanical]"));
        }
    }

    #[test]
    fn the_tokenizer_keeps_quoted_remote_commands_whole() {
        let s = segments("ssh host 'cargo build && x' | tee out; ls");
        assert_eq!(s[0], vec!["ssh", "host", "cargo build && x"]);
        assert_eq!(s[1], vec!["tee", "out"]);
        assert_eq!(s[2], vec!["ls"]);
    }

    // ---- review fixes (#83 F1-F7) ----

    fn fake_proc(entries: &[(&str, &str, Option<&str>, &str)]) -> tempfile::TempDir {
        // (pid, comm, exe target, cmdline)
        let d = tempfile::tempdir().unwrap();
        for (pid, comm, exe, cmdline) in entries {
            let p = d.path().join(pid);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(p.join("cmdline"), cmdline.replace(' ', "\0")).unwrap();
            if let Some(e) = exe {
                std::os::unix::fs::symlink(e, p.join("exe")).unwrap();
            }
            std::fs::write(p.join("status"), format!("Name:\t{comm}\nPPid:\t1\n")).unwrap();
        }
        d
    }

    #[test]
    fn f1_claude_code_is_counted_by_exe_path_even_though_comm_is_the_version_string() {
        let d = fake_proc(&[
            ("100", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude"),
            ("101", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"),
            ("102", "codex", None, "codex"),
            ("103", "pi", None, "pi"),
            ("104", "bash", Some("/usr/bin/bash"), "bash"),
            ("105", "node", Some("/usr/bin/node"), "node server.js"),
        ]);
        assert_eq!(count_sessions_in(d.path()), 4, "100,101,102,103 are sessions; bash and node are not");
        std::fs::create_dir_all(d.path().join("self")).unwrap(); // non-numeric entries are ignored
        assert_eq!(count_sessions_in(d.path()), 4);
        assert_eq!(count_sessions_in(&d.path().join("missing")), 0, "unreadable /proc fails open");
    }

    #[test]
    fn f2_a_stale_lead_marker_designates_nobody_and_the_lead_is_found_by_ancestry() {
        let d = fake_proc(&[("200", "claude", None, "claude")]);
        assert_eq!(live_marker_pid(d.path(), "200\n"), Some(200));
        assert_eq!(live_marker_pid(d.path(), "999"), None, "dead pid: stale marker");
        assert_eq!(live_marker_pid(d.path(), "junk"), None);
        // 300 -> 200 -> 1: 200 is an ancestor of 300
        let t = fake_proc(&[("200", "claude", None, "claude"), ("300", "bash", None, "bash")]);
        std::fs::write(t.path().join("300/status"), "PPid:\t200\n").unwrap();
        assert!(has_ancestor(t.path(), 300, 200));
        assert!(!has_ancestor(t.path(), 300, 555));
        // a stale marker: lead_marked false => the cap refuses nobody, even over it
        let stale = Host { local_sessions: 5, lead_marked: false, ..ws() };
        assert_eq!(refused("ls", &stale), None);
    }

    #[test]
    fn f2_an_over_cap_non_lead_session_can_still_close_sessions_and_reach_the_cluster() {
        let over = Host {
            local_sessions: 4,
            lead_marked: true,
            ..ws()
        };
        for ok in [
            "orca terminal close abc",
            "orca-ide agent stop x",
            "ssh build-host-a 'pct exec guest -- ls'",
            "kill 1234",
            "scp a build-host-a:/c",
            "orca terminal list && ssh build-host-a ls",
        ] {
            assert_eq!(refused(ok, &over), None, "{ok}");
        }
        for bad in ["ls", "orca terminal close abc && ls", "cat /etc/hostname"] {
            assert_eq!(refused(bad, &over), Some("R-C"), "{bad}");
        }
        assert!(check("Edit", &json!({"file_path": "/x/a.rs"}), &over).is_err(), "edits stay refused");
    }

    #[test]
    fn f3_cargo_slot_and_cargo_slot2_are_local_builds_and_are_refused_like_cargo() {
        for c in ["cargo-slot build", "cargo-slot2 build --release", "/home/u/.claude/bin/cargo-slot2 test"] {
            let r = check("Bash", &bash(c), &ws()).unwrap_err();
            assert_eq!(r.rule, "R-C", "{c}");
            assert!(r.message.contains("builds ON the workstation"), "{}", r.message);
        }
        assert_eq!(refused("box-run --host box cargo test", &ws()), None);
        assert_eq!(
            refused("ssh build-host-a 'pct exec guest -- cargo build'", &ws()),
            None
        );
        let text = RULES.iter().find(|r| r.0 == "R-C").unwrap().2;
        assert!(text.contains("cargo-slot and cargo-slot2 build ON the workstation"), "{text}");
        assert!(!text.contains("(ssh, cargo-slot, box-run stay allowed)"));
        assert!(text.contains("NOT a complete gate"));
    }

    #[test]
    fn f4_clone_needs_a_chained_set_with_the_limits_in_the_same_command() {
        let ok = "pct clone 9000 700 --full 1 && pct set 700 --cpuunits 20 --cpulimit 3 --memory 8192";
        assert_eq!(refused(ok, &Host::default()), None);
        assert_eq!(
            refused(
                "ssh root@host 'qm clone 1 2 && qm set 2 --cpuunits 20 --cpulimit 2 --memory 4096'",
                &Host::default()
            ),
            None
        );
        for bad in [
            "pct clone 9000 700",
            "pct clone 9000 700 && pct set 700 --cpuunits 20",
            "qm clone 1 2 --memory 2048",
            "pct clone 1 2 && qm set 2 --cpuunits 20 --cpulimit 2 --memory 4096",
        ] {
            let r = check("Bash", &bash(bad), &Host::default()).unwrap_err();
            assert_eq!(r.rule, "R-E", "{bad}");
            assert!(r.message.contains("clone") && r.message.contains("set"), "{}", r.message);
        }
        // create still takes the three flags itself
        assert_eq!(refused("pct create 7 t --cpuunits 20 --cpulimit 3 --memory 512", &Host::default()), None);
    }

    #[test]
    fn f5_report_files_are_read_and_a_plain_delay_is_not_a_slip() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.md");
        let good = d.path().join("good.md");
        std::fs::write(&bad, "slip: the build is late because of the queue").unwrap();
        std::fs::write(&good, "slip: cause: queue. next action: rerun at 21:00 AEDT").unwrap();
        for flag in ["--body-file", "--text-file", "--question-file"] {
            let c = format!("orca orchestration send {flag} {}", bad.display());
            assert_eq!(refused(&c, &Host::default()), Some("R-A"), "{c}");
            let c = format!("orca orchestration send {flag}={}", good.display());
            assert_eq!(refused(&c, &Host::default()), None, "{c}");
        }
        assert_eq!(refused("orca orchestration send --body-file /nonexistent/x", &Host::default()), None, "unreadable file: nothing to lint");
        assert_eq!(refused("orca orchestration send --body-file -", &Host::default()), None);
        // delay / delayed alone are not slips (TCP delay, delayed ack)
        assert!(lint_report("the TCP delay is 40 ms and the ack is delayed").is_ok());
        assert!(lint_report("missed the target for PR1").is_err());
        assert!(lint_report("we are running late against the 21:00 target").is_err());
        assert!(lint_report("slipped: cause: queue; next action: rerun 21:00 AEDT").is_ok());
    }

    #[test]
    fn f6_a_hook_command_is_not_a_memory_server_and_shell_writes_are_caught() {
        let hook = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"memory\": \"x\", \"hooks\": [{\"command\": \"telos-hook gate\"}]"});
        assert!(check("Edit", &hook, &Host::default()).is_ok(), "a memory key plus an unrelated command is not a server entry");
        let server = json!({"file_path": "/home/u/.claude.json", "new_string": "\"memory-x\": {\"type\": \"stdio\", \"command\": \"m\"}"});
        assert_eq!(check("Edit", &server, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        for bad in [
            "sed -i 's/}/,\"memoryfold\":{}}/' /home/u/.claude/settings.json",
            "echo '[mcp_servers.memory]' >> /home/u/.codex/config.toml",
            "jq '.mcpServers.memoryfold={}' /home/u/.claude.json | tee /home/u/.claude.json",
            "cp /x/memoryfold.json /home/u/.claude/settings.json",
        ] {
            assert_eq!(refused(bad, &Host::default()), Some("R-F"), "{bad}");
        }
        for ok in ["grep memoryfold /home/u/.claude/settings.json", "sed -i s/a/b/ /x/notes.md", "echo hi > /x/out.txt"] {
            assert_eq!(refused(ok, &Host::default()), None, "{ok}");
        }
    }

    #[test]
    fn f7_wrappers_and_package_installs_are_covered_and_the_text_says_what_is_not() {
        for c in [
            "timeout 600 cargo build", "sudo -u x cargo build", "nice -n 10 env FOO=1 cargo test", "stdbuf -oL cargo build",
            "pip install requests", "pip3 install x", "uv pip install x", "npm install", "pnpm add x", "bun i", "yarn add x", "npx foo",
            "gh repo clone a/b", "git clone x",
            // item 220: a help flag AFTER a script or subcommand is that script's argument, so the script runs
            "npm run build --help",
        ] {
            assert_eq!(refused(c, &ws()), Some("R-C"), "{c}");
        }
        for ok in ["pip list", "uv --version", "gh pr list", "git fetch origin", "npm --help", "node -v"] {
            assert_eq!(refused(ok, &ws()), None, "{ok}");
        }
    }

    #[test]
    fn item_495_every_wrapper_value_rule_is_load_bearing() {
        // Each row finds `cargo` with the real table and must NOT find it when that one value rule is suppressed.
        // Deleting the rule from `wrapper_value_words` fails the first assertion; a rule that is not what finds the
        // command (a duplicate, or a flag wrongly listed as value-taking) fails the second.
        let cases = [
            ("bwrap --dev-bind / / cargo build", "bwrap", "--dev-bind"),
            ("bwrap --bind / / cargo build", "bwrap", "--bind"),
            ("bwrap --ro-bind / / cargo build", "bwrap", "--ro-bind"),
            ("bwrap --chdir /tmp cargo build", "bwrap", "--chdir"),
            ("bwrap --setenv FOO bar cargo build", "bwrap", "--setenv"),
            ("bwrap --unshare-all --dev-bind / / cargo build", "bwrap", "--dev-bind"),
            ("proot -b /:/ cargo build", "proot", "-b"),
            ("proot -r / cargo build", "proot", "-r"),
            ("proot -w /tmp cargo build", "proot", "-w"),
            ("chroot --userspec 0:0 / cargo build", "chroot", "--userspec"),
            ("unshare -R / cargo build", "unshare", "-R"),
            ("unshare --map-user alice cargo build", "unshare", "--map-user"),
            ("unshare -w /tmp cargo build", "unshare", "-w"),
            ("nsenter -t pid cargo build", "nsenter", "-t"),
            ("nsenter -N fd cargo build", "nsenter", "-N"),
            ("nsenter -W /tmp cargo build", "nsenter", "-W"),
        ];
        for (cmd, wrapper, opt) in cases {
            let words: Vec<String> = shell_words(cmd).into_iter().map(|(w, _, _)| w).collect();
            let real = command_of(&words).map(|(c, _)| c);
            assert_eq!(real, Some("cargo"), "the real wrapper table must find the wrapped command: {cmd}");
            let mutant = command_of_with(&words, Some((wrapper, opt))).map(|(c, _)| c);
            assert_ne!(mutant, Some("cargo"), "the mutant that drops `{wrapper} {opt}` still found the wrapped command, so the row does not prove that rule: {cmd}");
        }
    }

    #[test]
    fn item_220_a_js_refusal_says_what_it_is_and_an_install_keeps_its_old_text() {
        let js = check("Bash", &bash("bun test"), &ws()).unwrap_err().message;
        assert!(js.contains("JavaScript tooling") && js.contains("as the only argument"), "{js}");
        let install = check("Bash", &bash("bun install"), &ws()).unwrap_err().message;
        assert!(install.contains("No cargo, rustc, nix, docker, package install"), "{install}");
        let text = RULES.iter().find(|r| r.0 == "R-C").unwrap().2;
        assert!(text.contains("JS_RUNNERS") && text.contains("tests/r_c_table.tsv") && text.contains("ONLY argument"), "{text}");
    }

    // ---- re-check residuals (#83 R1-R3) ----

    #[test]
    fn r1_orca_provider_exec_wrappers_are_not_sessions_and_cmdline_alone_is_not_enough() {
        let d = fake_proc(&[
            ("100", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude"),
            ("101", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"),
            // the wrappers: stream-json on the cmdline, by comm and by argv0, even with a claude exe path
            ("200", "orca-provider-exec", Some("/usr/bin/node"), "orca-provider-exec claude --output-format stream-json"),
            ("201", "node", Some("/usr/bin/node"), "/opt/orca/bin/orca-provider-exec claude --output-format stream-json"),
            ("202", "orca-provider-e", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"), // comm is truncated to 15 bytes
            ("204", "node", Some("/usr/bin/node"), "node /opt/orca/bin/orca-provider-exec claude --output-format stream-json"),
            ("205", "2.1.332", Some("/x/orca-provider-exec"), "claude"),
            ("203", "node", Some("/usr/bin/node"), "node claude --output-format stream-json"),
        ]);
        assert_eq!(count_sessions_in(d.path()), 2, "only the two real Claude processes");
    }

    #[test]
    fn r2_an_over_cap_session_cannot_launch_more_sessions_but_can_close_and_inspect() {
        let over = Host { local_sessions: 9, lead_marked: true, ..ws() };
        for bad in [
            "orca orchestration worker-start --spec x", "orca orchestration send --type handoff --body x", "orca orchestration send --type question --body x", "orca orchestration ask --question x", "orca orchestration send --subject x", "orca agent launch claude", "orca-ide agent launch x", "orca terminal create",
            "orca worktree create x", "orca bot item add x", "orca status && orca orchestration worker-start --spec x",
        ] {
            assert_eq!(refused(bad, &over), Some("R-C"), "{bad}");
        }
        for ok in [
            "orca agent close abc",
            "orca terminal close abc",
            "orca status",
            "orca terminal list",
            "orca worktree ps",
            "orca bot item list",
            "orca bot work list",
            "orca bot chats",
            "orca orchestration check",
            "orca orchestration reply --id m --body ok",
            "orca orchestration send --type status --body x",
            "orca orchestration send --type reply --body x",
            "orca orchestration send --type=status --body x",
            "orca-ide agent stop x",
            "ssh build-host-a 'pct exec guest -- ls'",
            "kill 12",
        ] {
            assert_eq!(refused(ok, &over), None, "{ok}");
        }
    }

    #[test]
    fn r2_a_reused_pid_does_not_keep_a_dead_leads_marker_alive() {
        // pid 400 is alive but is bash, not an agent: a bare-pid marker is stale
        let d = fake_proc(&[("400", "bash", Some("/usr/bin/bash"), "bash"), ("401", "claude", None, "claude")]);
        assert_eq!(live_marker_pid(d.path(), "400"), None, "reused pid, not an agent");
        assert_eq!(live_marker_pid(d.path(), "401"), Some(401));
        // with a starttime in the marker the starttime must match
        std::fs::write(d.path().join("401/stat"), "401 (claude code) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 98765 0 0").unwrap();
        assert_eq!(live_marker_pid(d.path(), "401 98765"), Some(401));
        assert_eq!(live_marker_pid(d.path(), "401 11111"), None, "same pid, different process start");
        std::fs::write(d.path().join("400/stat"), "400 (bash) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 555 0 0").unwrap();
        assert_eq!(live_marker_pid(d.path(), "400 555"), Some(400), "an explicit starttime match wins over the comm check");
    }

    #[test]
    fn r3_the_report_file_limit_is_stated_in_the_rule_text() {
        let t = RULES.iter().find(|r| r.0 == "R-A").unwrap().2;
        assert!(t.contains("KNOWN LIMIT") && t.contains("SAME shell command"), "{t}");
        // and it is the real behaviour: a file that does not exist yet is not linted
        assert_eq!(refused("echo 'slip' > /nonexistent-dir-x/r.md && orca orchestration send --body-file /nonexistent-dir-x/r.md", &Host::default()), None);
    }
}

#[cfg(test)]
mod heredoc_tests {
    use super::*;

    fn host() -> Host {
        Host { workstation: true, ..Host::default() }
    }

    #[test]
    fn a_heredoc_that_cannot_be_told_from_arithmetic_or_is_never_closed_hides_nothing() {
        // The live gate's secrets floor refuses these first (unparseable heredoc), so they are not shared table rows; R-C
        // alone must still see the command.
        for c in ["echo $((1<<2))\ncargo build\n2", "cat <<EOF\ncargo build", "cat <<EOF\nprose\nbun test"] {
            assert!(check("Bash", &serde_json::json!({ "command": c }), &host()).is_err(), "{c:?}");
        }
    }

    #[test]
    fn split_heredocs_removes_bodies_and_keeps_everything_else() {
        let (out, docs) = split_heredocs("cat <<'EOF' > f\nprose\nmore\nEOF\nls");
        assert_eq!(out, "cat <<'EOF' > f\nls");
        assert_eq!((docs[0].line.as_str(), docs[0].body.as_str(), docs[0].ord, docs[0].quoted), ("cat <<'EOF' > f", "prose\nmore\n", 0, true));
        let (out, docs) = split_heredocs("echo \"<<EOF\"\nls");
        assert_eq!(out, "echo \"<<EOF\"\nls");
        assert!(docs.is_empty());
        let (_, docs) = split_heredocs("cat <<-X\n\tbody\n\tX\n");
        assert_eq!(docs[0].body, "\tbody\n");
        let h = Host { workstation: true, ..Host::default() };
        assert!(check("Bash", &serde_json::json!({"command": "cat <<-EOF > n\n\tcargo build\n\tEOF"}), &h).is_ok());
        assert!(check("Bash", &serde_json::json!({"command": "bash <<-EOF\n\tcargo build\n\tEOF"}), &h).is_err());
        assert_eq!(docs[0].body, "\tbody\n");
    }
}

/// A tool whose name says it runs a shell command (any case): Bash, shell, exec, exec_command, local_shell,
/// run_shell_command, an MCP shell tool, a terminal tool.
fn shellish(name_lower: &str) -> bool {
    ["bash", "shell", "exec", "terminal"].iter().any(|k| name_lower.contains(k)) || name_lower == "run_command"
}

/// The command a tool call carries, found the way [`check_payload`] finds it (`tool` is the runtime's tool name, any
/// case): the command of a shell-like tool, or a `command`-like key of any other tool's input. `None` when the call
/// carries no command to judge. The hook's policy gate uses it to tell a call the floors judge from a pure read.
pub fn command_in(input: &Value, tool: &str) -> Option<String> {
    let name = tool.to_ascii_lowercase();
    find_command(input, 0, shellish(&name))
}

/// Whether a tool's execution contract IS a supplied shell command (the name
/// says so: bash, shell, exec, terminal, run_command). Only such a tool is
/// judged by its command; every other tool's command-like field is incidental.
pub fn is_shell_like(tool: &str) -> bool {
    shellish(&tool.to_ascii_lowercase())
}

const COMMAND_KEYS: &[&str] = &["command", "cmd", "script", "shell_command", "command_line", "commandLine"];
const EXPLICIT_COMMAND_KEYS: &[&str] = &["command", "cmd", "shell_command", "command_line", "commandLine"];
const INPUT_KEYS: &[&str] = &["tool_input", "toolInput", "input", "arguments", "args", "parameters", "params"];
const TOOL_KEYS: &[&str] = &["tool_name", "toolName", "tool", "name"];

fn quote_word(w: &str) -> String {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "_./=:@%+,-".contains(c)) {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

/// The command text of a value: a string as is, an argv array joined with each element quoted (`["bash","-lc","a && b"]`
/// becomes `bash -lc 'a && b'`).
fn command_value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_string) => Some(a.iter().filter_map(Value::as_str).map(quote_word).collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// Find the command in a tool input by known keys: a string or an argv array under `command`, `cmd`, `shell_command`,
/// `command_line`, `commandLine` (explicit command keys, any tool) and, for a SHELL-LIKE tool only, also `script`, a bare
/// string input, a JSON string holding such an object, and strings under `args`, `arguments`, `input`, `params`: those
/// are prose for other tools (a Skill's `args`, a Workflow's `script`, an MCP tool's text). Objects are searched
/// two levels down.
fn find_command(input: &Value, depth: u8, shell: bool) -> Option<String> {
    match input {
        Value::String(s) => {
            if !shell {
                return None;
            }
            let t = s.trim_start();
            if t.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    return find_command(&v, depth + 1, shell);
                }
            }
            Some(s.clone())
        }
        Value::Object(m) => {
            for k in if shell { COMMAND_KEYS } else { EXPLICIT_COMMAND_KEYS } {
                if let Some(c) = m.get(*k).and_then(command_value) {
                    return Some(c);
                }
            }
            if depth < 3 {
                for k in INPUT_KEYS {
                    if let Some(c) = m.get(*k).and_then(|v| find_command(v, depth + 1, shell)) {
                        return Some(c);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// The key paths of a payload, two levels deep, for the refusal note: `tool_name,tool_input{weird{line}}`.
pub fn payload_shape(v: &Value) -> String {
    fn walk(v: &Value, depth: u8) -> String {
        match v {
            Value::Object(m) => m.iter().map(|(k, c)| if depth < 3 && c.is_object() { format!("{k}{{{}}}", walk(c, depth + 1)) } else { k.clone() }).collect::<Vec<_>>().join(","),
            Value::Array(_) => "[..]".to_string(),
            _ => String::new(),
        }
    }
    walk(v, 0)
}

fn string_leaves<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|c| string_leaves(c, out)),
        Value::Object(m) => m.values().for_each(|c| string_leaves(c, out)),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// R-X: bounded experiment loops (ScientistTwo's stage loop, arXiv:2609.19644)
// ---------------------------------------------------------------------------

/// The sentence every R-X refusal carries: what to write instead.
pub const LOOP_REMEDY: &str = "declare a numeric max_rounds for the loop (for example `max_rounds: 6`) so the experiment loop is bounded and critic-gated by construction";

/// The flags whose VALUE is a brief passed inline on a launcher command line.
pub const BRIEF_FLAGS: &[&str] = &["--spec", "--brief", "--prompt", "--task"];

/// A loop phrase found in text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopFinding {
    /// The phrase, lowercase as it was matched.
    pub phrase: String,
    /// 1-based line number.
    pub line: usize,
}

/// The phrases that describe an iterate-until-good loop. Deliberately a closed list: `until` alone is ordinary prose
/// ("wait until the build finishes", "the file stays until the next run") and is never judged. The compiled-in
/// bootstrap table (`policy_tables`); a deployed artefact's `bounded_loops.phrases` replaces it for the process.
pub const LOOP_PHRASES: &[&str] = &[
    "until green",
    "until it passes",
    "until they pass",
    "until tests pass",
    "until the tests pass",
    "until the suite passes",
    "until the build passes",
    "until the reviewer is satisfied",
    "until reviewer is satisfied",
    "until review passes",
    "until the review passes",
    "until clean",
    "until approved",
    "until accepted",
    "re-run until",
    "rerun until",
    "retry until",
    "repeat until",
    "loop until",
    "iterate until",
    "keep going until",
    "keep iterating until",
    "keep re-running until",
    "keep rerunning until",
];

/// `needle` in `hay` as whole words: `until clean` does not match `until cleanup`, and `until tests pass` does not
/// match inside a longer word.
fn contains_phrase(hay: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let start = from + i;
        let end = start + needle.len();
        let before = start == 0 || !hay[..start].chars().next_back().map(char::is_alphanumeric).unwrap_or(false);
        let after = end >= hay.len() || !hay[end..].chars().next().map(char::is_alphanumeric).unwrap_or(false);
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

/// A structured audit record: JSONL, one object per line. It carries no brief text beyond the loop phrase, so the
/// sweep can measure how often a loop was about to be unbounded without storing what the brief said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditEvent {
    /// `unbounded_loop_refused`, `rounds_exhausted` or `verdict_malformed`.
    pub event: &'static str,
    /// The loop phrase (empty when the event is not about a phrase).
    pub loop_phrase: String,
    /// Rounds declared or left, when the event knows them.
    pub rounds: Option<u32>,
}

impl AuditEvent {
    pub fn new(event: &'static str, loop_phrase: impl Into<String>, rounds: Option<u32>) -> AuditEvent {
        AuditEvent { event, loop_phrase: loop_phrase.into(), rounds }
    }

    /// The one JSONL line. `lane` and `item` are supplied by the caller (`TELOS_LANE` / `TELOS_TASK_ID` in the hook)
    /// so the pure floor stays free of the environment.
    pub fn jsonl(&self, now: i64, lane: &str, item: &str) -> String {
        json!({
            "ts": now,
            "rule": "R-X",
            "event": self.event,
            "loop": self.loop_phrase,
            "lane": lane,
            "item": item,
            "rounds": self.rounds,
        })
        .to_string()
    }
}

/// The loop phrases in `text`, one per line and phrase. The phrases are the tables in force (`policy_tables`):
/// the deployed artefact's closed list when one is in force, else [`LOOP_PHRASES`].
pub fn loop_phrases(text: &str) -> Vec<LoopFinding> {
    let mut out = Vec::new();
    let tables = policy_tables::tables();
    for (i, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        for phrase in &tables.loop_phrases {
            if contains_phrase(&lower, phrase) {
                out.push(LoopFinding { phrase: phrase.clone(), line: i + 1 });
            }
        }
    }
    out
}

fn digits_after(s: &str, key: &str) -> Option<u32> {
    let i = s.find(key)? + key.len();
    let digits: String = s[i..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn digits_before(s: &str, key: &str) -> Option<u32> {
    let i = s.find(key)?;
    s[..i]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|w| !w.is_empty())
        .next_back()?
        .parse()
        .ok()
}

fn digits_after_at(s: &str, key: &str) -> Option<usize> {
    let i = s.find(key)? + key.len();
    let rest = &s[i..];
    let start = rest.find(|c: char| c.is_ascii_digit())?;
    let len = rest[start..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len() - start);
    Some(i + start + len)
}

fn digits_before_at(s: &str, key: &str) -> Option<usize> {
    let i = s.find(key)?;
    s[..i].chars().any(|c| c.is_ascii_digit()).then_some(i)
}

/// `pre <digits> post` where the number is ADJACENT to `post` (only digits and spaces between): `max 3 rounds` is a
/// bound, `max 2 attempts, rounds are unlimited` is not. Returns the index just after `post`.
fn number_between_at(l: &str, pre: &str, post: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = l[from..].find(pre) {
        let start = from + i + pre.len();
        if let Some(j) = l[start..].find(post) {
            let between = l[start..start + j].trim();
            if !between.is_empty() && between.chars().all(|c| c.is_ascii_digit()) {
                return Some(start + j + post.len());
            }
        }
        from = start;
    }
    None
}

fn digit_before_at(s: &str, key: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = s[from..].find(key) {
        let at = from + i;
        if s[..at].chars().rev().take(12).any(|c| c.is_ascii_digit()) {
            return Some(at + key.len());
        }
        from = at + key.len();
    }
    None
}

/// A qualifier after a bound that withdraws it: `max 3 rounds, rounds are unlimited` is not a bound.
const UNBOUNDED_QUALIFIERS: &[&str] = &["unlimited", "no limit", "without limit", "no cap", "indefinitely", "open-ended"];

/// Does this line declare a NUMERIC round bound? `max_rounds: 6`, `rounds: 4`, `at most 3 rounds`,
/// `bounded by 2 rounds`, `5 rounds max`, `<= 3 rounds`. A bare count ("7 round-trips") is NOT a bound: it is a
/// history, not a budget. The number must sit in the same clause as `rounds`, and the bound is withdrawn by an
/// unbounded qualifier after it or by a LOOP that starts after it (a bound in an earlier clause does not bound a
/// later loop).
pub fn line_has_round_bound(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    let mut at: Option<usize> = None;
    for key in ["max_rounds", "max rounds", "max-rounds", "round limit", "round_limit", "rounds:", "rounds left:", "rounds_left"] {
        if at.is_none() {
            at = digits_after_at(&l, key);
        }
    }
    for key in ["rounds left", "rounds remaining", "remaining rounds"] {
        if at.is_none() {
            at = digits_before_at(&l, key);
        }
    }
    for (pre, post) in [("at most ", " rounds"), ("no more than ", " rounds"), ("bounded by ", " rounds"), ("up to ", " rounds"), ("max ", " rounds")] {
        if at.is_none() {
            at = number_between_at(&l, pre, post);
        }
    }
    if at.is_none() {
        at = digit_before_at(&l, " rounds max");
    }
    if at.is_none() {
        at = digit_before_at(&l, " rounds maximum");
    }
    if at.is_none() && (l.contains("<=") || l.contains('≤')) && l.contains("round") {
        at = Some(l.len());
    }
    let Some(pos) = at else { return false; };
    let rest = &l[pos..];
    !UNBOUNDED_QUALIFIERS.iter().any(|q| rest.contains(*q))
        && !policy_tables::tables().loop_phrases.iter().any(|p| contains_phrase(rest, p))
}

/// A standalone declaration line (`max_rounds: 6`, `round limit: 4`) is the lane's budget and bounds every loop in
/// the brief. A bound that is prose beside one loop (`bounded by 3 rounds`) bounds only the loops near it.
fn is_global_bound(line: &str) -> bool {
    let l = line.trim().to_ascii_lowercase();
    ["max_rounds", "max rounds", "max-rounds", "round limit", "round_limit"]
        .iter()
        .any(|k| l.starts_with(*k))
        && line_has_round_bound(line)
}

/// The loop phrases in `text` with no numeric bound: no standalone `max_rounds` line anywhere in the brief, and no
/// bound on the line before the loop or the three lines after it. The window is deliberate: a brief states its loop
/// and its budget together ("Loop until green.\nmax_rounds: 6").
pub fn unbounded_loops(text: &str) -> Vec<LoopFinding> {
    let lines: Vec<&str> = text.lines().collect();
    let global = lines.iter().any(|l| is_global_bound(l));
    loop_phrases(text)
        .into_iter()
        .filter(|f| {
            let at = f.line - 1;
            let lo = at.saturating_sub(1);
            let hi = (at + 4).min(lines.len());
            !global && !lines[lo..hi].iter().any(|l| line_has_round_bound(l))
        })
        .collect()
}

/// The R-X refusal for written text: the first unbounded loop, named by phrase and line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefRefusal {
    pub message: String,
    pub audit: AuditEvent,
}

/// R-X over text that is WRITTEN (a brief, an orchestration spec, a dispatch body).
pub fn brief_refusal(text: &str) -> Option<BriefRefusal> {
    let loops = unbounded_loops(text);
    let first = loops.first()?;
    Some(BriefRefusal {
        message: format!(
            "the brief describes an iterate-until-good loop (\"{}\", line {}) with no numeric max_rounds bound. {LOOP_REMEDY}",
            first.phrase, first.line
        ),
        audit: AuditEvent::new("unbounded_loop_refused", first.phrase.clone(), None),
    })
}

/// R-X over a COMMAND LINE: a brief passed inline to a launcher (`--spec`, `--brief`, `--prompt`, `--task`, and `-p`
/// after `intent` or an agent runtime).
pub fn brief_launch_refusal(command: &str) -> Option<BriefRefusal> {
    brief_launch_refusal_at(command, 0)
}

fn brief_launch_refusal_at(command: &str, depth: u8) -> Option<BriefRefusal> {
    if depth > 4 {
        return None;
    }
    for (words, _) in split_segments(command) {
        let cmd = words.first().map(|w| base(w)).unwrap_or("");
        let short_p_is_a_brief = cmd == "intent" || launches_agent(&words, 0);
        let mut i = 0;
        while i < words.len() {
            let w = &words[i];
            let (flag, inline) = match w.split_once('=') {
                Some((f, v)) => (f.to_ascii_lowercase(), Some(v.to_string())),
                None => (w.to_ascii_lowercase(), None),
            };
            let is_brief = BRIEF_FLAGS.contains(&flag.as_str()) || (short_p_is_a_brief && flag == "-p");
            if is_brief {
                // the VALUE is the next WORD, not the next whitespace-separated piece: a quoted brief is one word
                if let Some(value) = inline.or_else(|| words.get(i + 1).cloned()) {
                    if let Some(mut r) = brief_refusal(&value) {
                        r.message.push_str(&format!(" (the brief passed inline as `{flag}`)"));
                        return Some(r);
                    }
                }
            }
            // a quoted inner command (`bash -c "orca ... --spec ..."`) is one word: read it as a command too
            if w.contains(char::is_whitespace) {
                if let Some(r) = brief_launch_refusal_at(w, depth + 1) {
                    return Some(r);
                }
            }
            i += 1;
        }
    }
    None
}

/// The critic's verdict at one stage. The paper's shape (Listing 1): accept, refine-with-feedback, or discard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Refine { feedback: String, rounds_used: u32, rounds_left: u32 },
    Discard { reason: String },
}

impl Verdict {
    pub fn merge_ready(&self) -> bool {
        matches!(self, Verdict::Accept)
    }

    /// At zero rounds the PR is closed with its trace kept; a discard is the only verdict that closes it.
    pub fn closes_pr(&self) -> bool {
        matches!(self, Verdict::Discard { .. })
    }

    /// The audit event this verdict owes, if any: an exhausted budget is recorded even when a caller constructs it.
    pub fn audit(&self) -> Option<AuditEvent> {
        match self {
            Verdict::Refine { rounds_left: 0, .. } => Some(AuditEvent::new("rounds_exhausted", "", Some(0))),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Verdict::Accept => "accept",
            Verdict::Refine { .. } => "refine",
            Verdict::Discard { .. } => "discard",
        }
    }
}

/// A malformed verdict. The audit event is present when the malformed verdict is an exhausted budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerdictError {
    pub message: String,
    pub audit: Option<AuditEvent>,
}

fn malformed(message: String) -> VerdictError {
    VerdictError { message, audit: None }
}

fn rounds_number(s: &str) -> Option<u32> {
    for key in ["rounds left", "rounds remaining", "remaining rounds"] {
        if let Some(n) = digits_before(s, key).or_else(|| digits_after(s, key)) {
            return Some(n);
        }
    }
    for key in ["rounds_left", "rounds-left", "rounds:"] {
        if let Some(n) = digits_after(s, key) {
            return Some(n);
        }
    }
    None
}

/// Parse a critic verdict against the item's declared budget.
///
/// * `MERGE-READY` (or `accept`) is [`Verdict::Accept`].
/// * `MERGE-AFTER-DISPOSITION` (or `refine` / `engineer`) is [`Verdict::Refine`] and MUST carry an explicit
///   remaining-rounds count (`rounds left: N`, `rounds_left=N`, `N rounds left`). At zero it is an error with an
///   exhausted-budget audit event: close the PR, keep its trace, open a new item for another round.
/// * `REJECT` (or `discard`) is [`Verdict::Discard`] and MUST carry a reason.
///
/// Anything else is malformed.
pub fn parse_verdict(text: &str, rounds_total: u32) -> Result<Verdict, VerdictError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(malformed("empty verdict: expected MERGE-READY, MERGE-AFTER-DISPOSITION (with rounds left) or REJECT".into()));
    }
    let end = trimmed
        .find(|c: char| c.is_whitespace() || matches!(c, ':' | '(' | ','))
        .unwrap_or(trimmed.len());
    let head = trimmed[..end].trim_end_matches(':').to_ascii_lowercase();
    let rest = trimmed[end..]
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '(' | ','))
        .trim()
        .to_string();
    match head.as_str() {
        "merge-ready" | "accept" | "accepted" => Ok(Verdict::Accept),
        "merge-after-disposition" | "refine" | "engineer" => {
            let lower = rest.to_ascii_lowercase();
            let Some(rounds_left) = rounds_number(&lower) else {
                return Err(malformed(
                    "MERGE-AFTER-DISPOSITION must carry an explicit remaining-rounds count (`rounds left: N`): a refine without a budget is an unbounded loop".into(),
                ));
            };
            if rounds_left == 0 {
                return Err(VerdictError {
                    message: "the round budget is exhausted (0 rounds left): close the PR with its trace kept; a further round needs a new item, never a re-opened PR".into(),
                    audit: Some(AuditEvent::new("rounds_exhausted", "", Some(0))),
                });
            }
            if rounds_left > rounds_total {
                return Err(malformed(format!(
                    "{rounds_left} rounds left exceeds the {rounds_total}-round budget declared for this item"
                )));
            }
            Ok(Verdict::Refine { feedback: rest, rounds_used: rounds_total - rounds_left, rounds_left })
        }
        "reject" | "rejected" | "discard" | "discarded" => {
            if rest.is_empty() {
                return Err(malformed("REJECT must carry a reason (`REJECT: <reason>`) so the discard is auditable".into()));
            }
            Ok(Verdict::Discard { reason: rest })
        }
        _ => Err(malformed(format!(
            "`{}` is not a verdict: expected MERGE-READY (accept), MERGE-AFTER-DISPOSITION (refine, with rounds left) or REJECT (discard)",
            trimmed[..end].trim()
        ))),
    }
}

/// The decision for a whole hook payload, whatever its shape. The tool name and the input are found by known keys
/// (`tool_name|toolName|tool|name`, `tool_input|toolInput|input|arguments|args|...`), the command inside the input by
/// known keys ([`find_command`]: string, argv array, `cmd`, nested `args`). When the shape is NOT recognised (no tool name,
/// or a shell-like tool with no command key) every string in the raw payload is checked as a command, with the heredoc and
/// quoted-prose exclusions of any command, and a refusal names the shape so a fixture is added.
pub fn check_payload(v: &Value, host: &Host) -> Result<(), Refusal> {
    check_payload_at(v, host, now_unix())
}

/// [`check_payload`] with a pinned clock.
pub fn check_payload_at(v: &Value, host: &Host, now: i64) -> Result<(), Refusal> {
    let tool = TOOL_KEYS.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).unwrap_or("");
    let input = INPUT_KEYS.iter().find_map(|k| v.get(*k)).unwrap_or(v);
    check_at(tool, input, host, now)?;
    let name = tool.to_ascii_lowercase();
    let known = find_command(input, 0, shellish(&name)).is_some()
        || matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit")
        || (!name.is_empty() && !shellish(&name));
    if known || !host.workstation {
        return Ok(());
    }
    let mut leaves = Vec::new();
    string_leaves(v, &mut leaves);
    for leaf in leaves.into_iter().filter(|l| *l != tool) {
        if let Err(mut r) = check("Bash", &serde_json::json!({ "command": leaf }), host) {
            r.message.push_str(&format!(" [unrecognised payload shape: {}; the command was found by scanning every string in the payload; add a fixture for this shape]", payload_shape(v)));
            return Err(r);
        }
    }
    Ok(())
}

#[cfg(test)]
mod floors_tests {
    use super::*;
    use serde_json::json;

    fn rule(cmd: &str) -> Option<&'static str> {
        check("Bash", &json!({ "command": cmd }), &Host::default()).err().map(|r| r.rule)
    }

    fn rule_at(cmd: &str, now: i64) -> Option<&'static str> {
        check_at("Bash", &json!({ "command": cmd }), &Host::default(), now).err().map(|r| r.rule)
    }

    #[test]
    fn the_address_and_bridge_classifiers_read_exactly_what_they_should() {
        assert_eq!(ipv4("192.0.2.5"), Some([192, 0, 2, 5]));
        assert_eq!(ipv4("10.0.63"), None);
        assert_eq!(ipv4("192.0.2.256"), None);
        assert!(in_net([192, 0, 2, 255], ([192, 0, 2, 0], 24)));
        assert!(!in_net([198, 18, 3, 1], ([192, 0, 2, 0], 24)));
        assert!(in_net([198, 18, 0, 7], ([198, 18, 0, 0], 24)));
        assert_eq!(
            forbidden_addresses("ip=192.0.2.5/24 gw=198.51.100.1"),
            vec!["192.0.2.5".to_string()]
        );
        assert_eq!(
            forbidden_addresses("198.18.0.9 and 1.2.3.4.5"),
            vec!["198.18.0.9".to_string()]
        );
        assert!(forbidden_addresses("198.51.100.26 203.0.113.1 198.18.2.3").is_empty());
        assert!(
            bridge_forbidden("vmbr9")
                && bridge_forbidden("testwan")
                && bridge_forbidden("vlan58")
                && bridge_forbidden("vmbr9.58")
        );
        assert!(
            !bridge_forbidden("vmbr362")
                && !bridge_forbidden("vlan364")
                && !bridge_forbidden("vmbr8589")
        );
        assert!(
            bridge_carries_vlan("vmbr362", 362)
                && bridge_carries_vlan("vlan364", 364)
                && bridge_carries_vlan("br362", 362)
        );
    }

    #[test]
    fn a_net_operand_is_parsed_and_judged() {
        let ops =
            net_operands("pct set 8123 --net0 bridge=vmbr9,ip=192.0.2.5/24,gw=192.0.2.1,tag=58");
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].bridge.as_deref(), Some("vmbr9"));
        assert_eq!(ops[0].tag, Some(58));
        assert_eq!(operand_forbidden(&ops[0]).as_deref(), Some("bridge=vmbr9"));
        let ok = net_operands("pct set 8123 --net0=virtio,bridge=vmbr362,ip=198.51.100.26/24");
        assert_eq!(ok[0].bridge.as_deref(), Some("vmbr362"));
        assert_eq!(operand_forbidden(&ok[0]), None);
        let (staging, production) = (documentation().0.segments[0], documentation().0.segments[1]);
        assert!(operand_in_segment(&ok[0], staging.vlan, staging.net));
        assert!(!operand_in_segment(&ok[0], production.vlan, production.net));
        assert!(!operand_in_segment(
            &parse_net_operand("virtio"),
            staging.vlan,
            staging.net
        ));
    }

    #[test]
    fn a_webfold_guest_on_a_forbidden_segment_is_refused_and_ordinary_work_is_not() {
        for bad in [
            "pct set 8123 --hostname example-one --net0 bridge=vmbr9",
            "pct set 8123 --hostname doc-one --net0 bridge=testwan,ip=192.0.2.23/24",
            "qm set 800 --hostname sample-1 --net0 virtio,bridge=vlan58",
            "pct create 700 t --hostname demo-a --net0 bridge=vmbr9.58",
            "pvesh create /nodes/host/lxc --hostname gamma-svc --net0 bridge=vmbr9",
            "pct restore 700 backup --hostname betatwo --net0 bridge=vmbr9",
            "ssh root@host 'pct set 8123 --hostname alphaone --net0 bridge=vmbr9'",
        ] {
            assert_eq!(rule(bad), Some("R-P"), "{bad}");
        }
        for ok in [
            "pct config 8123",
            "pct list",
            "pct status 8123",
            "ssh root@192.0.2.1 'ip addr'",
            "ping -c 1 192.0.2.1",
            "pct set 8123 --hostname example-one --net0 bridge=vmbr362,ip=198.51.100.26/24",
            "pct set 204 --net0 bridge=vmbr9",
            "pct set 431 --net0 bridge=vmbr9",
            "pct set 900 --hostname tenant-one --net0 bridge=vmbr9",
            "pct set 8123 --memory 4096",
            "qm set 800 --hostname doc-x --net0 virtio,bridge=vmbr362",
        ] {
            assert_eq!(rule(ok), None, "{ok}");
        }
    }

    #[test]
    fn a_placement_without_a_hostname_is_refused_by_default_until_the_marker_says_which_segment() {
        assert_eq!(
            rule("pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24"),
            Some("R-P")
        );
        assert_eq!(
            rule(
                "pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24 --webfold-segment=staging"
            ),
            None
        );
        assert_eq!(
            rule(
                "pct set 8123 --net0 bridge=vmbr364,ip=203.0.113.5/24 --webfold-segment production"
            ),
            None
        );
        assert_eq!(
            rule("pct set 8123 --net0 bridge=vmbr9 --webfold-segment=staging"),
            Some("R-P")
        );
        assert_eq!(
            rule("pct set 8123 --net0 bridge=vmbr8,ip=198.18.1.5/24 --webfold-segment=staging"),
            Some("R-P")
        );
        assert_eq!(rule("pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.5/24 --webfold-segment=production"), Some("R-P"));
        assert_eq!(
            rule("pct set 8123 --net0 bridge=vmbr362 --webfold-segment=dev"),
            Some("R-P")
        );
    }

    #[test]
    fn a_write_into_a_deployment_tree_carrying_a_forbidden_literal_is_refused() {
        for bad in [
            "echo 'bridge=vmbr9' > deploy/net/guest.yml",
            "printf 'ip: 192.0.2.23\\n' >> deploy/guests.yml",
            "sed -i 's/x/198.18.0.7/' deploy/net/vars.env",
            "tee deploy/README.md <<'EOF'\n192.0.2.0/24 is forbidden\nEOF",
            "ssh root@host 'echo vlan58 > deploy/net/x.yml'",
        ] {
            assert_eq!(rule(bad), Some("R-P"), "{bad}");
        }
        for ok in [
            "grep -n 192.0.2.5 deploy/net/guest.yml",
            "cat deploy/net/guest.yml",
            "echo 'bridge=vmbr362' > deploy/net/guest.yml",
            "sed -i 's/192.0.2.5/198.51.100.26/' deploy/net/guest.yml",
            "echo '192.0.2.5' > docs/notes.md",
            "echo '198.51.100.26' >> deploy/net/guest.yml",
        ] {
            assert_eq!(rule(ok), None, "{ok}");
        }
        let w = json!({"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr9\n"});
        assert_eq!(
            check("Write", &w, &Host::default()).err().map(|r| r.rule),
            Some("R-P")
        );
        let fine =
            json!({"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr362\n"});
        assert!(check("Write", &fine, &Host::default()).is_ok());
    }

    #[test]
    fn the_allow_list_may_only_lose_lines_and_a_line_matcher_is_a_glob() {
        assert!(
            deploy_path("deploy/x.yml")
                && deploy_path("/a/b/deploy/net/x.env")
                && !deploy_path("docs/deploy-notes.md")
        );
        assert_eq!(
            forbidden_literal("vlan589 is fine, vlan58 is not").as_deref(),
            Some("vlan58")
        );
        assert_eq!(forbidden_literal("bridge=vmbr98").as_deref(), None);
        let base = "deploy/a.yml # why\ndeploy/b.yml # why\n";
        // deleting a line is allowed; adding one or editing one is refused, and the refusal names the baseline
        assert!(allow_write_refusal(".telos/placement-allow", Some(base), "").is_none());
        assert!(allow_write_refusal(".telos/placement-allow", Some(base), "deploy/a.yml # why\n").is_none());
        assert!(allow_write_refusal(".telos/placement-allow", Some(base), base).is_none());
        let added = allow_write_refusal(".telos/placement-allow", Some(base), "deploy/a.yml # why\ndeploy/c.yml # why\n").unwrap();
        assert!(added.contains("deploy/c.yml # why") && added.contains("committed baseline") && added.contains("deploy/b.yml # why"), "{added}");
        let edited = allow_write_refusal(".telos/placement-allow", Some(base), "deploy/a.yml # why\ndeploy/b.yml # changed\n").unwrap();
        assert!(edited.contains("deploy/b.yml # changed"), "{edited}");
        // no baseline (git unavailable, untracked, no repository): fail closed
        let closed = allow_write_refusal(".telos/placement-allow", None, "").unwrap();
        assert!(closed.contains("could not be read") && closed.contains("fails closed"), "{closed}");
        assert!(glob_match("deploy/*.yml", "deploy/a.yml"));
        assert!(!glob_match("deploy/*.yml", "deploy/net/a.yml"));
        let entries = allow_entries("deploy/README.md # says it is forbidden\n192.0.2.0/24 is forbidden # the point\n# a comment\n");
        assert_eq!(entries.len(), 2);
        assert!(allowed_by(
            &entries,
            "deploy/README.md",
            "192.0.2.0/24 is forbidden"
        ));
        assert!(!allowed_by(
            &entries,
            "deploy/net/guest.yml",
            "ip: 192.0.2.5"
        ));
    }

    #[test]
    fn the_write_floor_closes_the_evasions_the_review_named() {
        // a producer piped into tee is part of what tee writes
        assert_eq!(
            rule("echo 'bridge=vmbr9' | tee deploy/net/guest.yml"),
            Some("R-P")
        );
        assert_eq!(
            rule("printf 'ip: 192.0.2.23\\n' | tee -a deploy/net/guest.yml"),
            Some("R-P")
        );
        assert_eq!(
            rule("echo '# 192.0.2.0/24 is forbidden' | tee deploy/net/SEGMENTS.md"),
            None,
            "a comment line stays prose"
        );
        assert_eq!(
            rule("echo 'bridge=vmbr362' | tee deploy/net/guest.yml"),
            None
        );
        // dd reads its if= operand
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.yml");
        std::fs::write(&bad, "net0: bridge=vmbr9\n").unwrap();
        assert_eq!(rule(&format!("dd if={} of=deploy/net/guest.yml", bad.display())), Some("R-P"));
        // a bare bridge name inside a substitution replacement
        assert_eq!(
            rule("sed -i 's/vmbr362/vmbr9/' deploy/net/guest.yml"),
            Some("R-P")
        );
        assert_eq!(
            rule("ssh root@198.18.0.2 'sed -i s/vmbr362/vmbr9/ deploy/net/guest.yml'"),
            Some("R-P")
        );
        assert_eq!(
            rule("sed -i 's/vmbr9/vmbr362/' deploy/net/guest.yml"),
            None,
            "remediation is judged on the replacement"
        );
        assert_eq!(bare_forbidden_bridge("vmbr9").as_deref(), Some("vmbr9"));
        assert_eq!(bare_forbidden_bridge("bridge=vmbr362"), None);
        assert_eq!(
            bare_forbidden_bridge(&documentation().0.forbidden_vlan.to_string()),
            None,
            "a bare number is not a bridge name"
        );
    }

    #[test]
    fn a_read_that_names_a_model_is_never_a_model_operand() {
        // finding F2 of the review: ordinary reads whose text carries a `model = "..."` assignment
        for ok in [
            "sed -n '/model =/p' agent.toml",
            "sed -n '/model: /p' agent.toml",
            "grep -n 'model = \"foo/bar\"' agent.toml",
            "awk '/model = \"kimi\\/k2\"/' agent.toml",
            "git log -S 'model = \"foo/bar\"'",
            "git commit -m 'model = \"foo/bar\"'",
            "echo 'model = \"foo/bar\"'",
            "cat agent.toml",
            "jq .model agent.json",
            "grep -n 'model' agent.toml",
            "git blame agent.toml",
            "tail -f agent.toml",
            "head -5 agent.toml",
            "awk -F: '/^model/{print $2}' agent.toml",
            "pct exec guest -- cat /etc/agent.toml",
            "ssh root@host 'grep -n model agent.toml'",
            "rg 'model = ' .",
            "git show HEAD:telos-harness/policy/pools.toml",
            "printf 'model = \"foo/bar\"\\n'",
        ] {
            assert_eq!(rule(ok), None, "{ok}");
        }
        // the floor still bites on a real launch and on a real write of such a line
        assert_eq!(rule("pi --model kimi/k2"), Some("R-M"));
        assert_eq!(rule("echo 'model = \"kimi/k2\"' > config.toml"), Some("R-M"));
        assert_eq!(rule("sed -i 's/model = .*/model = \"kimi\\/k2\"/' config.toml"), Some("R-M"));
        // -m is read only where an agent is launched
        assert_eq!(rule("pi -m kimi/k2"), Some("R-M"));
        assert_eq!(rule("ssh root@host 'pi -m kimi/k2'"), Some("R-M"));
        assert_eq!(rule("bash -c \"pi -m kimi/k2\""), Some("R-M"));
        assert_eq!(rule("git commit -m 'kimi/k2' -- src/api/pi"), None, "a path that contains pi is not a launch");
        assert_eq!(rule("git commit -m 'kimi/k2'"), None);
        assert_eq!(rule("my-tool -m kimi/k2"), None, "an unknown runtime is outside the -m list");
        assert_eq!(rule("my-tool --model kimi/k2"), Some("R-M"), "--model is read on any command");
        assert_eq!(rule("aider --model kimi/k2"), Some("R-M"));
        for l in ["goose", "droid", "antigravity", "codebuddy", "claude-agent-teams"] {
            assert_eq!(rule(&format!("{l} -m kimi/k2")), Some("R-M"), "{l}");
        }
    }

    /// Orca item 678/679: the R-M floor guards AGENT MODEL SELECTION (which pool a lane runs on), not SERVING BINARY
    /// arguments (which checkpoint a benchmark loads). The owner, 18 Dec: refusing `--model <gguf-path>` for
    /// llama-server on the test machine is a cage, not a boundary. Orca item 679 (the independent review's HOLE): the
    /// path test ran BEFORE the provider pin, so a file named like the operand hid the composed pool id.
    ///
    /// (a) an EXISTING ABSOLUTE file is a checkpoint, not a pool id - and only when no provider composes it.
    #[test]
    fn an_existing_checkpoint_path_is_not_a_pool_id_and_a_missing_one_still_is() {
        let now = rfc3339_to_unix("2026-12-12T00:00:00Z").unwrap();
        // The child run: the parent put `k2` and `zai/glm-5.4` in this cwd, so the old code exempted both operands
        // as existing files and the pool they compose to was never judged. The env var is the only difference.
        if std::env::var_os("RM_RELATIVE_CWD").is_some() {
            assert_eq!(rule_at("pi --provider kimi --model k2", now), Some("R-M"), "a bare model name is pinned to its provider, not exempted as a file");
            assert_eq!(rule_at("pi --model ./zai/glm-5.4", now), Some("R-M"), "a relative operand is judged as the pool it names");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let ckpt = d.path().join("weights.gguf");
        std::fs::write(&ckpt, b"gguf").unwrap();
        let ckpt = ckpt.display().to_string();
        assert_eq!(rule_at(&format!("pi --model {ckpt}"), now), None, "an existing absolute checkpoint path is not a pool id");
        assert_eq!(rule_at(&format!("llama-server --model {ckpt}"), now), None);
        assert_eq!(rule_at(&format!("my-tool --model {ckpt}"), now), None);
        // ORDER: with a provider the operand is COMPOSED first, so an existing file never hides the pool id.
        assert_eq!(rule_at(&format!("pi --provider kimi --model {ckpt}"), now), Some("R-M"));
        assert_eq!(model_flag_operands(&format!("pi --provider kimi --model {ckpt}")), vec![format!("kimi/{}", ckpt.to_ascii_lowercase())]);
        assert_eq!(rule_at("pi --provider kimi --model k2", now), Some("R-M"));
        // a nonexistent .gguf is still refused: a lane cannot smuggle an id as a fake path
        let absent = d.path().join("absent.gguf").display().to_string();
        assert_eq!(rule_at(&format!("pi --model {absent}"), now), Some("R-M"), "a fake path is not an exemption");
        assert_eq!(rule_at(&format!("my-tool --model {absent}"), now), Some("R-M"));
        // a DIRECTORY is not a checkpoint: the exemption requires a regular file
        let dir = d.path().join("weights-dir.gguf");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(rule_at(&format!("pi --model {}", dir.display()), now), Some("R-M"));
        // the relative spellings with the files REALLY present, in a child process whose cwd holds them
        std::fs::create_dir_all(d.path().join("zai")).unwrap();
        std::fs::write(d.path().join("zai/glm-5.4"), b"x").unwrap();
        std::fs::write(d.path().join("k2"), b"x").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "owner_floor::floors_tests::an_existing_checkpoint_path_is_not_a_pool_id_and_a_missing_one_still_is", "--test-threads=1"])
            .env("RM_RELATIVE_CWD", "1")
            .current_dir(d.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "the cwd child failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }

    /// (b) a KNOWN serving binary loads a checkpoint: its `--model` / `-m` operand is never pool-checked.
    #[test]
    fn a_known_serving_binary_loads_a_checkpoint_not_a_pool() {
        let now = rfc3339_to_unix("2026-12-12T00:00:00Z").unwrap();
        for ok in [
            "llama-server --model /models/MiniMax-M4-Q4_K_M.gguf",
            "llama-server --model=/models/x.gguf --ctx-size 8192",
            "nice llama-server --model /models/x.gguf",
            "llama-cli --model /models/x.gguf",
            "llama-bench --model /models/x.gguf",
            "vllm serve MiniMax/MiniMax-M4 --tensor-parallel-size 2",
            "vllm --model some/unlisted-id",
            "python -m vllm.entrypoints.openai.api_server --model some/unlisted-id",
            "python -m sglang.launch_server --model some/unlisted-id",
            "sglang --model some/unlisted-id",
            "magnitude --model some/unlisted-id",
            "strata --model some/unlisted-id",
        ] {
            assert_eq!(rule_at(ok, now), None, "{ok}");
        }
    }

    /// (c) an AGENT invocation is pool-checked exactly as today: serving names never leak into it.
    #[test]
    fn an_agent_invocation_keeps_the_model_pool_check_unchanged() {
        let now = rfc3339_to_unix("2026-12-12T00:00:00Z").unwrap();
        assert_eq!(rule_at("pi --model kimi/k2", now), Some("R-M"));
        assert_eq!(rule_at("pi --model some/unlisted-model", now), Some("R-M"));
        assert_eq!(rule_at("orca orchestration worker-start --model opencode-go/subq-savant-1.5", now), None);
        assert_eq!(rule_at("orca orchestration worker-start --model opencode-go/subq-savant-1.4-free", now), Some("R-M"));
        assert_eq!(rule_at("orca orchestration worker-start --model opencode-go/not-a-free-route", now), Some("R-M"));
        assert_eq!(rule_at("pi --model openai-codex/gpt-6.2-sol", now), Some("R-M"));
        assert_eq!(rule_at("pi -m kimi/k2", now), Some("R-M"));
        // a serving binary named INSIDE an agent's command does not exempt the agent's operand
        assert_eq!(rule_at("bash -c 'llama-server --help; pi --model kimi/k2'", now), Some("R-M"));
    }

    /// Incident 1 (Operately DMoBInVN0hdFW2acVokGN9): `openai-codex/gpt-6.2-sol` was refused by R-M with no end date
    /// (correctly, by the policy), while the plural `--models` spelling passed the floor and the split
    /// `--provider P --model M` spelling lost its provider.
    #[test]
    fn incident_1_the_codex_hold_is_pinned_explicit_and_effective() {
        let now = rfc3339_to_unix("2026-12-12T00:00:00Z").unwrap();
        let far = rfc3339_to_unix("2030-01-01T00:00:00Z").unwrap();
        // the denial remains effective in every spelling a dispatcher or pi accepts, at any clock
        for bad in [
            "orca orchestration worker-start --spec s --agent pi --model openai-codex/gpt-6.2-sol",
            "pi --model openai-codex/gpt-6.2-sol",
            "pi --model openai-codex/gpt-6.2-sol:high",
            "pi --provider openai-codex --model gpt-6.2-sol",
            "pi --provider=openai-codex --model=gpt-6.2-sol",
            "pi --models openai-codex/gpt-6.2-sol",
            "pi --models=openai-codex/gpt-6.2-sol",
            "pi --models zai/glm-5.4,openai-codex/gpt-6.2-sol",
            "pi -p x --models openai-codex/gpt-6.2-sol --thinking high",
        ] {
            for t in [now, far] {
                assert_eq!(rule_at(bad, t), Some("R-M"), "{bad} at {t}");
            }
        }
        // the requested provider stays pinned: the split spelling is judged by the openai-codex policy line, never as
        // a bare unlisted id whose printed remedy would allow the model under no provider at all
        for split in ["pi --provider openai-codex --model gpt-6.2-sol", "pi --provider=openai-codex --model=gpt-6.2-sol"] {
            let m = check_at("Bash", &json!({ "command": split }), &Host::default(), now).unwrap_err().message;
            assert!(m.contains("`openai-codex/gpt-6.2-sol`") && m.contains("name = \"openai-codex\""), "{m}");
            assert!(!m.contains("id = \"gpt-6.2-sol\""), "{m}");
        }
        assert_eq!(model_flag_operands("pi --provider openai-codex --model gpt-6.2-sol"), vec!["openai-codex/gpt-6.2-sol"]);
        // the requested provider is never dropped: an operand under another provider is that provider's id
        assert_eq!(model_flag_operands("pi --provider openrouter --model zai/glm-5.4"), vec!["openrouter/zai/glm-5.4"]);
        assert_eq!(model_flag_operands("pi --provider zai --model zai/glm-5.4"), vec!["zai/glm-5.4"]);
        assert_eq!(rule_at("pi --provider openrouter --model zai/glm-5.4", now), Some("R-M"));
        assert_eq!(rule_at("pi --provider zai --model zai/glm-5.4", now), None);
        // no substitution: the API and paid-fallback spellings of the same model are not allowances
        for other in ["pi --model openai/gpt-6.2-sol", "pi --model openrouter/openai/gpt-6.2-sol", "pi --models openrouter/openai/gpt-6.2-sol"] {
            assert_eq!(rule_at(other, now), Some("R-M"), "{other}");
        }
        // stale/unknown is explicit: the refusal says the provider quota is unknown and the hold never lapses by clock
        let m = check_at("Bash", &json!({ "command": "pi --model openai-codex/gpt-6.2-sol" }), &Host::default(), far).unwrap_err().message;
        assert!(m.contains("no end date") && m.contains(NO_END_DATE), "{m}");
        // allowed models stay allowed in the new spellings, and bare pi is untouched
        for ok in ["pi --models zai/glm-5.4,minimax/MiniMax-M4", "pi --provider zai --model glm-5.4", "pi -p x"] {
            assert_eq!(rule_at(ok, now), None, "{ok}");
        }
    }

    /// The delivered R-M rule carries no state or date of its own: the states come from the compiled policy, so the
    /// rule can no longer promise an openai-codex date the policy dropped (incident 1).
    #[test]
    fn incident_1_the_delivered_r_m_rule_cannot_drift_from_the_policy() {
        let raw = RULES.iter().find(|r| r.0 == "R-M").unwrap().2;
        assert!(!raw.contains("2026-") && !raw.contains("openai-codex") && !raw.contains("zai/glm"), "{raw}");
        let delivered = constraints().into_iter().find(|c| c.id == "R-M").unwrap().text;
        assert!(delivered.contains("openai-codex/* exhausted with NO end date"), "{delivered}");
        let (pools, models) = parse_pools(POOLS_POLICY);
        for e in pools.iter().chain(models.iter()) {
            assert!(delivered.contains(&e.name), "{} missing from {delivered}", e.name);
            if let Some(u) = &e.until {
                assert!(delivered.contains(u.as_str()), "{u} missing from {delivered}");
            }
        }
        // every instant the delivered text names is one the policy names
        for (i, _) in delivered.match_indices("20") {
            if let Some(d) = delivered.get(i..i + 20) {
                if rfc3339_to_unix(d).is_some() {
                    assert!(POOLS_POLICY.contains(d), "{d} is not in the policy");
                }
            }
        }
    }

    #[test]
    fn the_model_pool_floor_refuses_the_banned_pools_and_the_exhausted_ones() {
        let before = rfc3339_to_unix("2026-12-08T00:00:00Z").unwrap();
        let after = rfc3339_to_unix("2026-12-12T00:00:00Z").unwrap();
        assert!(before < after);
        for bad in [
            "orca orchestration worker-start --model kimi-coding/k3.1-pro",
            "pi -p x --model kimi/k2",
            "orca agent launch --agent moonshotai/moon-1",
            "pi --model=kimi-coding/k3.1-pro",
        ] {
            assert_eq!(rule_at(bad, before), Some("R-M"), "{bad}");
        }
        let codex = "orca orchestration worker-start --model openai-codex/gpt-6.1-sol";
        assert_eq!(rule_at(codex, before), Some("R-M"), "{codex}");
        assert_eq!(rule_at(codex, after), Some("R-M"), "{codex} has no date: exhausted until the owner's reset");
        let sonnet = "pi -p x --model anthropic/claude-sonnet-5-5";
        assert_eq!(rule_at(sonnet, before), Some("R-M"), "{sonnet}");
        assert_eq!(rule_at(sonnet, after), None, "{sonnet} after its until time");
        // an UNLISTED model is refused: a floor that allows whatever is new is not a floor
        let unlisted = check_at("Bash", &json!({ "command": "pi --model some/unlisted-model" }), &Host::default(), before).unwrap_err().message;
        assert!(unlisted.contains("some/unlisted-model") && unlisted.contains("[[model]]"), "{unlisted}");
        // opencode-go is MODEL-granular: the successor the provider names is allowed at every clock,
        // the paid models are exhausted until their date, and the retired free route is banned at
        // every clock (the provider answered HTTP 410 ModelDeprecated for it on 2026-12-23,
        // naming subq-savant-1.5 as the replacement)
        let successor = "orca orchestration worker-start --model opencode-go/subq-savant-1.5";
        assert_eq!(rule_at(successor, before), None, "{successor}");
        assert_eq!(rule_at(successor, after), None, "{successor}");
        let retired = "orca orchestration worker-start --model opencode-go/subq-savant-1.4-free";
        assert_eq!(rule_at(retired, before), Some("R-M"), "{retired}");
        assert_eq!(rule_at(retired, after), Some("R-M"), "{retired} is banned, not exhausted: no clock revives it");
        let retired_msg = check_at("Bash", &json!({ "command": "pi --model opencode-go/subq-savant-1.4-free" }), &Host::default(), before).unwrap_err().message;
        assert!(retired_msg.contains("opencode-go/subq-savant-1.4-free") && retired_msg.contains("banned") && retired_msg.contains(POLICY_FILE), "{retired_msg}");
        let paid = "orca orchestration worker-start --model opencode-go/subq-savant-1.4";
        assert_eq!(rule_at(paid, before), Some("R-M"), "{paid}");
        let later = rfc3339_to_unix("2026-12-27T00:00:00Z").unwrap();
        assert_eq!(rule_at(successor, later), None, "{successor}");
        assert_eq!(rule_at(retired, later), Some("R-M"), "{retired}");
        assert_eq!(rule_at(paid, later), None, "{paid} after its until time");
        // a model of that provider that the policy does not name is refused as UNLISTED, at every clock
        let go = "orca agent launch --model opencode-go/go-1";
        assert_eq!(rule_at(go, before), Some("R-M"), "{go}");
        assert_eq!(rule_at(go, after), Some("R-M"), "{go}");
        assert_eq!(rule_at(go, later), Some("R-M"), "{go}");
        // the opencode CLI's spelling is NOT an allowance the owner granted: refused as unlisted
        let alias = "pi --model opencode/subq-savant-1.4-free";
        assert_eq!(rule_at(alias, before), Some("R-M"), "{alias}");
        let alias_msg = check_at("Bash", &json!({ "command": alias }), &Host::default(), before).unwrap_err().message;
        assert!(alias_msg.contains("opencode/subq-savant-1.4-free") && alias_msg.contains(POLICY_FILE) && alias_msg.contains("[[model]]"), "{alias_msg}");
        for ok in [
            "orca orchestration worker-start --model minimax/MiniMax-M4",
            "pi -p x --model zai/glm-5.4",
            "pi",
            "pi -p 'do the thing'",
            "git commit -m 'kimi-coding is banned'",
            "git commit -m 'kimi/k2'",
        ] {
            assert_eq!(rule_at(ok, before), None, "{ok}");
        }
        // the refusal names the MODEL and the policy line that decided it
        let m = check_at("Bash", &json!({ "command": "pi --model anthropic/claude-sonnet-5-5" }), &Host::default(), before).unwrap_err().message;
        assert!(m.contains("anthropic/claude-sonnet-5-5") && m.contains("2026-12-11T13:00:00Z") && m.contains("[[pool]]"), "{m}");
        let c = check_at("Bash", &json!({ "command": "pi --model openai-codex/gpt-6.1-sol" }), &Host::default(), before).unwrap_err().message;
        assert!(c.contains("openai-codex/gpt-6.1-sol") && c.contains("owner's reset"), "{c}");
        let cfg = json!({"file_path": "/home/u/.codex/config.toml", "content": "model = \"kimi-coding/k3.1-pro\"\n"});
        assert_eq!(check("Write", &cfg, &Host::default()).err().map(|r| r.rule), Some("R-M"));
        let good = json!({"file_path": "/home/u/.codex/config.toml", "content": "model = \"zai/glm-5.4\"\n"});
        assert!(check("Write", &good, &Host::default()).is_ok());
    }

    #[test]
    fn a_file_that_carries_a_forbidden_literal_is_refused_when_it_is_copied_or_piped_into_a_deployment_tree() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("new.yml");
        std::fs::write(&bad, "net0: bridge=vmbr9\nip: 192.0.2.23/24\n").unwrap();
        let good = d.path().join("ok.yml");
        std::fs::write(&good, "net0: bridge=vmbr362\nip: 198.51.100.26/24\n").unwrap();
        let src = bad.display().to_string();
        let oksrc = good.display().to_string();
        assert_eq!(rule(&format!("cp {src} deploy/net/guest.yml")), Some("R-P"));
        assert_eq!(rule(&format!("cat {src} | tee deploy/net/guest.yml")), Some("R-P"));
        assert_eq!(rule(&format!("cat {src} > deploy/net/guest.yml")), Some("R-P"));
        assert_eq!(rule(&format!("cp {oksrc} deploy/net/guest.yml")), None);
        assert_eq!(rule(&format!("cp {src} docs/notes.yml")), None);
    }

    #[test]
    fn a_forbidden_literal_in_a_message_or_a_comment_is_not_a_placement() {
        for ok in [
            "git commit -m \"moved the guest off 192.0.2.23\"",
            "git commit -m 'the router is 192.0.2.1'",
            "gh pr comment 89 --body \"the old bridge was bridge=vmbr9\"",
            "gh issue comment 12 --body '198.18.0.7 is the hypervisor'",
            "orca bot item comment 286 --text 'we left vlan58 behind'",
            "orca orchestration send --type status --body 'guest moved off 192.0.2.23'",
            "echo '# 192.0.2.0/24 is forbidden' > deploy/net/SEGMENTS.md",
            "tee deploy/net/SEGMENTS.md <<'EOF'\n# 192.0.2.0/24 and 198.18.0.0/24 are forbidden\n// bridge=vmbr9 is forbidden\nEOF",
        ] {
            assert_eq!(rule(ok), None, "{ok}");
        }
        // a real placement in the same command is still refused, and so is a non-comment line in the same file
        assert_eq!(
            rule("pct set 8123 --hostname doc-two --net0 bridge=vmbr9 # moved off 192.0.2.23"),
            Some("R-P")
        );
        assert_eq!(
            rule("printf '# note\\nbridge=vmbr9\\n' > deploy/net/guest.yml"),
            Some("R-P")
        );
        assert_eq!(
            rule("printf '# note\nbridge=vmbr9\n' > deploy/net/guest.yml"),
            Some("R-P")
        );
    }

    #[test]
    fn the_policy_file_parses_and_names_what_the_owner_named() {
        let (pools, models) = parse_pools(POOLS_POLICY);
        let names: Vec<&str> = pools.iter().map(|p| p.name.as_str()).collect();
        for n in ["kimi-coding", "kimi", "moonshotai", "openai-codex", "anthropic"] {
            assert!(names.contains(&n), "{n} missing from the policy");
        }
        // opencode-go is per model and NEVER provider-wide: a provider entry would refuse the free route
        assert!(!names.contains(&"opencode-go"), "opencode-go must have no [[pool]] entry");
        let ids: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        for m in [
            "minimax/minimax-m4", "minimax/minimax-m3", "zai/glm-5.4", "zai/glm-5.3", "zai/glm-5.3-flash",
            "opencode-go/subq-savant-1.4-free", "opencode-go/subq-savant-1.4", "opencode-go/gpt-5.6-luna",
            "opencode-go/subq-savant-1.5",
        ] {
            assert!(ids.contains(&m), "{m} missing from the model entries");
        }
        // exactly ONE allowed entry for opencode-go, and it is the successor the provider names
        let go_allowed: Vec<&str> = models.iter().filter(|m| m.state == "allowed" && m.name.starts_with("opencode")).map(|m| m.name.as_str()).collect();
        assert_eq!(go_allowed, vec!["opencode-go/subq-savant-1.5"], "{go_allowed:?}");
        assert!(!ids.contains(&"opencode/subq-savant-1.4-free"), "the alias is not an allowance the owner granted");
        assert!(!ids.contains(&"opencode/subq-savant-1.5"), "the successor's alias is not an allowance either");
        // a [[model]] block that is followed by a [[pool]] block is not lost
        let (p2, m2) = parse_pools("[[model]]\nid = \"a/b\"\nstate = \"allowed\"\n\n[[pool]]\nname = \"c\"\nstate = \"banned\"\n");
        assert_eq!(m2.len(), 1, "{m2:?}");
        assert_eq!(p2.len(), 1, "{p2:?}");
        let codex = pools.iter().find(|p| p.name == "openai-codex").unwrap();
        assert!(codex.until.is_none(), "openai-codex is exhausted until the owner's reset, not a date");
        assert!(codex.reason.as_deref().unwrap_or("").contains("owner's reset"));
        let retired = models.iter().find(|m| m.name == "opencode-go/subq-savant-1.4-free").unwrap();
        assert_eq!(retired.state, "banned", "the provider retired this route (HTTP 410 ModelDeprecated, 2026-12-23)");
        let retired_reason = retired.reason.as_deref().unwrap_or("");
        assert!(retired_reason.contains("ModelDeprecated") && retired_reason.contains("2026-12-23"), "the reason is the provider's dated answer: {retired_reason}");
        assert!(retired.lanes.is_none(), "a banned route carries no width");
        let successor = models.iter().find(|m| m.name == "opencode-go/subq-savant-1.5").unwrap();
        assert_eq!(successor.state, "allowed");
        assert_eq!(successor.lanes.as_deref(), Some("2"));
        let successor_reason = successor.reason.as_deref().unwrap_or("");
        assert!(successor_reason.contains("2026-12-23"), "the reason says when the route was probed: {successor_reason}");
    }

    // ---- the placement policy (Orca item 331): the map is data, and the public tree carries only the documentation one ----

    #[test]
    fn the_documentation_policy_parses_and_is_what_the_vectors_use() {
        let d = documentation();
        assert_eq!(d.0.source, PolicySource::Documentation);
        assert_eq!(
            d,
            Placement::default(),
            "a direct call of an R-P function is judged by the documentation map"
        );
        assert_eq!(d.0.forbidden.len(), 2);
        assert_eq!(
            d.0.segments.iter().map(|s| s.name).collect::<Vec<_>>(),
            vec!["staging", "production"]
        );
        assert!(
            d.0.forbidden.iter().all(|n| n.net.1 == 24)
                && d.0.segments.iter().all(|s| s.net.1 == 24),
            "the vectors keep /24 prefix lengths"
        );
        assert_eq!(
            placement_remedy(&d),
            "place Webfold guests on VLAN 362 (staging) or 364 (production); the lab network 192.0.2.0/24 and the hypervisor management network 198.18.0.0/24 are forbidden"
        );
        assert!(
            placement_summary(&d).contains("the documentation policy"),
            "{}",
            placement_summary(&d)
        );
        // every network the documentation policy names is an RFC 5737 documentation block or an RFC 2544 benchmarking
        // block: none of them can be a real cluster's
        for n in
            d.0.forbidden
                .iter()
                .map(|n| n.net)
                .chain(d.0.segments.iter().map(|s| s.net))
        {
            assert!(
                matches!(
                    (n.0[0], n.0[1]),
                    (192, 0) | (198, 51) | (198, 18) | (203, 0)
                ),
                "{}.{}.{}.0/{} is not a documentation or benchmarking block",
                n.0[0],
                n.0[1],
                n.0[2],
                n.1
            );
        }
    }

    #[test]
    fn a_policy_is_parsed_or_the_floor_is_closed_never_a_guess() {
        let ok = Placement::parse(
            r#"{"forbidden":[{"label":"the test net","net":"192.0.2.0/24"}],"forbidden_bridges":["vmbr9"],"forbidden_vlan":58,
                "segments":[{"name":"staging","vlan":362,"net":"198.51.100.0/24"}],"known_non_webfold_vmids":["204"],
                "guest_prefixes":["doc-"],"guest_names":["alphaone"]}"#,
            PolicySource::Private,
        )
        .unwrap();
        assert_eq!(ok.0.source, PolicySource::Private);
        assert_eq!(ok.0.segments[0].vlan, 362);
        assert_eq!(ok.0.forbidden_bridges, ["vmbr9"].as_slice());
        assert_eq!(ok.0.segments[0].net, ([198, 51, 100, 0], 24));
        for bad in [
            "not json",
            "[]",
            "{}",
            r#"{"forbidden":"x"}"#,
            r#"{"forbidden":[],"forbidden_bridges":[],"forbidden_vlan":99999,"segments":[],"known_non_webfold_vmids":[],"guest_prefixes":[],"guest_names":[]}"#,
            r#"{"forbidden":[{"label":"x","net":"192.0.2.0/24"}],"forbidden_bridges":[],"forbidden_vlan":58,"segments":[{"name":"s","vlan":362,"net":"300.0.0.0/24"}],"known_non_webfold_vmids":[],"guest_prefixes":[],"guest_names":[]}"#,
        ] {
            assert!(
                Placement::parse(bad, PolicySource::Private).is_err(),
                "{bad} must not parse"
            );
        }
        let closed = Placement::closed("test: why");
        assert_eq!(closed.closed_why(), Some("test: why"));
        assert_eq!(documentation().closed_why(), None);
    }

    #[test]
    fn without_a_policy_that_can_judge_the_placement_floor_fails_closed() {
        let closed = Host {
            placement: Placement::closed("test: no policy"),
            ..Host::default()
        };
        let place = json!({ "command": "pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24 --webfold-segment=staging" });
        let r = check("Bash", &place, &closed).unwrap_err();
        assert_eq!(r.rule, "R-P");
        assert!(
            r.message.contains("[owner-floor R-P]")
                && r.message.contains("test: no policy")
                && r.message.contains("REFUSED BY DEFAULT (fail closed)")
                && r.message.contains("TELOS_PLACEMENT_POLICY_JSON"),
            "{}",
            r.message
        );
        assert_eq!(
            check(
                "Bash",
                &json!({ "command": "pct set 8123 --net0 bridge=vmbr9" }),
                &closed
            )
            .err()
            .map(|r| r.rule),
            Some("R-P")
        );
        // what carries no --net operand is not a placement and is not R-P's to judge
        assert!(check("Bash", &json!({ "command": "pct config 8123" }), &closed).is_ok());
        // a write into a deployment tree, or to the allow-list, cannot be judged either: refused
        let w = check(
            "Write",
            &json!({"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr362\n"}),
            &closed,
        )
        .unwrap_err();
        assert_eq!(w.rule, "R-P");
        assert!(
            w.message.contains("cannot be judged") && w.message.contains("test: no policy"),
            "{}",
            w.message
        );
        assert_eq!(
            check(
                "Write",
                &json!({"file_path": "/repo/.telos/placement-allow", "content": ""}),
                &closed
            )
            .err()
            .map(|r| r.rule),
            Some("R-P")
        );
        // while a write anywhere else, and a read, are not R-P's to judge
        assert!(check(
            "Write",
            &json!({"file_path": "/repo/src/main.rs", "content": "fn main() {}\n"}),
            &closed
        )
        .is_ok());
        assert!(check(
            "Bash",
            &json!({ "command": "cat deploy/net/guest.yml" }),
            &closed
        )
        .is_ok());
        // and the control: the same calls with the documentation policy judge as the table says
        assert!(check("Bash", &place, &Host::default()).is_ok());
        assert!(check(
            "Write",
            &json!({"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr362\n"}),
            &Host::default()
        )
        .is_ok());
    }

    #[test]
    fn a_workstation_running_the_documentation_policy_is_closed_not_inert() {
        // the tripwire lives where the host is built from the environment, not in the floor: an injected Host with
        // the documentation policy still judges the documentation vectors (the table runs on one)
        let ws = Host {
            workstation: true,
            ..Host::default()
        };
        assert!(check("Bash", &json!({ "command": "pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24 --webfold-segment=staging" }), &ws).is_ok());
        // the live gate judges by the host policy: the documentation map AT A HOST PATH is closed on a workstation
        // (by its map, not by its source) and judges anywhere else; a private policy compiled into the build wins
        let dir = policy_dir("workstation");
        let path = dir.join(POLICY_FILE_NAME);
        std::fs::write(&path, documentation_policy_json()).unwrap();
        let paths = [path.clone()];
        let on = placement_for_dirs(true, &paths, None);
        let off = placement_for_dirs(false, &paths, None);
        if compiled_placement().0.source == PolicySource::Private {
            // an owner's build: the compiled private policy wins over the host file, on and off the workstation
            assert_eq!(on.0.source, PolicySource::Private);
            assert_eq!(off.0.source, PolicySource::Private);
        } else {
            assert!(
                on.closed_why().unwrap().contains("documentation placement policy"),
                "{}",
                on.closed_why().unwrap()
            );
            assert!(on.closed_why().unwrap().contains(&path.display().to_string()));
            assert_eq!(off.closed_why(), None);
            assert!(off.same_map(&documentation()));
            assert!(matches!(off.0.source, PolicySource::Host(p) if p == path.to_str().unwrap()));
        }
        // and the policy of the host is what is judged, not the documentation default
        let other = Host {
            placement: Placement::parse(
                r#"{"forbidden":[{"label":"the other net","net":"192.0.2.0/24"}],"forbidden_bridges":["vmbr8"],"forbidden_vlan":58,"segments":[{"name":"staging","vlan":362,"net":"198.51.100.0/24"}],"known_non_webfold_vmids":[],"guest_prefixes":["doc-"],"guest_names":[]}"#,
                PolicySource::Private,
            )
            .unwrap(),
            ..Host::default()
        };
        // the untagged bridge is forbidden under the other policy; the vmbr-shaped forbidden one is not
        assert_eq!(
            check(
                "Bash",
                &json!({ "command": "pct set 8123 --hostname doc-one --net0 bridge=vmbr8" }),
                &other
            )
            .err()
            .map(|r| r.rule),
            Some("R-P")
        );
        assert_eq!(
            check(
                "Bash",
                &json!({ "command": "pct set 8123 --hostname doc-one --net0 bridge=vmbr9" }),
                &other
            )
            .err()
            .map(|r| r.rule),
            None
        );
        // after those calls the thread is back on the documentation map
        assert_eq!(placement(), documentation());
        assert_eq!(
            bridge_forbidden("vmbr9") && !bridge_forbidden("vmbr8"),
            true
        );
    }

    /// A fresh scratch directory for a policy file (under the workspace target dir, never a real config dir).
    fn policy_dir(name: &str) -> std::path::PathBuf {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/tmp")
            .join(format!("placement-policy-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn the_host_policy_is_looked_for_in_the_config_dir_then_etc() {
        let etc = std::path::PathBuf::from(SYSTEM_POLICY_PATH);
        assert_eq!(
            policy_paths(Some("/x"), Some("/h")),
            vec![std::path::PathBuf::from("/x/telos/placement-policy.json"), etc.clone()]
        );
        // XDG unset (or empty) falls back to ~/.config
        let home = vec![std::path::PathBuf::from("/h/.config/telos/placement-policy.json"), etc.clone()];
        assert_eq!(policy_paths(None, Some("/h")), home);
        assert_eq!(policy_paths(Some("  "), Some("/h")), home);
        // with neither, only the system path is looked in
        assert_eq!(policy_paths(None, None), vec![etc]);
    }

    #[test]
    fn no_policy_on_the_host_closes_the_floor_and_the_refusal_names_every_path() {
        let root = policy_dir("absent");
        let first = root.join("config").join(POLICY_FILE_NAME);
        let second = root.join("etc").join(POLICY_FILE_NAME);
        let closed = policy_on_host(&[first.clone(), second.clone()]).unwrap_err();
        let why = closed.closed_why().unwrap();
        for p in [&first, &second] {
            assert!(why.contains(&p.display().to_string()), "{why}");
        }
        assert!(
            why.contains("documentation placement policy") && why.contains("TELOS_PLACEMENT_POLICY_JSON"),
            "{why}"
        );
        // the R-P refusal carries the same reason, and so the paths, to the agent
        let host = Host {
            placement: closed,
            ..Host::default()
        };
        let r = check("Bash", &json!({ "command": "pct set 8123 --net0 bridge=vmbr9" }), &host).unwrap_err();
        assert_eq!(r.rule, "R-P");
        assert!(
            r.message.contains(&first.display().to_string())
                && r.message.contains(&second.display().to_string()),
            "{}",
            r.message
        );
    }

    #[test]
    fn a_host_policy_is_read_from_the_first_path_that_exists_and_never_falls_through() {
        let root = policy_dir("read");
        let first = root.join("config");
        let second = root.join("etc");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let f = first.join(POLICY_FILE_NAME);
        let s = second.join(POLICY_FILE_NAME);
        // only the second exists: it is read, and it is the documentation map row for row
        std::fs::write(&s, documentation_policy_json()).unwrap();
        let p = policy_on_host(&[f.clone(), s.clone()]).unwrap();
        assert_eq!(p.closed_why(), None);
        assert!(p.same_map(&documentation()));
        assert!(matches!(p.0.source, PolicySource::Host(at) if at == s.to_str().unwrap()));
        // the first exists too now: it wins
        let other = r#"{"forbidden":[{"label":"the other net","net":"192.0.2.0/24"}],"forbidden_bridges":["vmbr8"],"forbidden_vlan":58,"segments":[{"name":"staging","vlan":362,"net":"198.51.100.0/24"}],"known_non_webfold_vmids":[],"guest_prefixes":["doc-"],"guest_names":[]}"#;
        std::fs::write(&f, other).unwrap();
        let p = policy_on_host(&[f.clone(), s.clone()]).unwrap();
        assert!(matches!(p.0.source, PolicySource::Host(at) if at == f.to_str().unwrap()));
        assert!(!p.same_map(&documentation()));
        assert_eq!(p.0.forbidden_bridges, ["vmbr8"].as_slice());
        // a file that is present but does not parse CLOSES the floor: the second path is not tried
        std::fs::write(&f, "not json").unwrap();
        let closed = policy_on_host(&[f.clone(), s.clone()]).unwrap_err();
        let why = closed.closed_why().unwrap();
        assert!(why.contains(&f.display().to_string()) && why.contains("does not parse"), "{why}");
        // present but not readable as a file (a directory) is closed too
        std::fs::remove_file(&f).unwrap();
        std::fs::create_dir_all(&f).unwrap();
        let closed = policy_on_host(&[f.clone(), s.clone()]).unwrap_err();
        assert!(
            closed.closed_why().unwrap().contains("cannot be read"),
            "{}",
            closed.closed_why().unwrap()
        );
    }

    #[test]
    fn the_runtime_override_wins_over_the_host_paths_and_a_bad_one_closes() {
        let root = policy_dir("override");
        let path = root.join(POLICY_FILE_NAME);
        std::fs::write(&path, documentation_policy_json()).unwrap();
        let paths = [path];
        // no override, or an empty one, is the file
        assert!(matches!(live_placement(&paths, None).0.source, PolicySource::Host(_)));
        assert!(matches!(live_placement(&paths, Some("  ")).0.source, PolicySource::Host(_)));
        // the override wins, and is the private policy in the environment
        let other = r#"{"forbidden":[{"label":"the other net","net":"192.0.2.0/24"}],"forbidden_bridges":["vmbr8"],"forbidden_vlan":58,"segments":[{"name":"staging","vlan":362,"net":"198.51.100.0/24"}],"known_non_webfold_vmids":[],"guest_prefixes":["doc-"],"guest_names":[]}"#;
        let p = live_placement(&paths, Some(other));
        assert_eq!(p.0.source, PolicySource::Environment);
        assert_eq!(p.0.forbidden_bridges, ["vmbr8"].as_slice());
        // one that does not parse closes, it does not fall back to the file
        let closed = live_placement(&paths, Some("not json"));
        assert!(
            closed.closed_why().unwrap().contains("TELOS_PLACEMENT_POLICY_JSON"),
            "{}",
            closed.closed_why().unwrap()
        );
    }

    #[test]
    fn the_r_p_rule_is_delivered_with_the_policy_in_force() {
        let c = constraints();
        let r = c.iter().find(|x| x.id == "R-P").unwrap();
        assert!(
            r.text.contains("telos-harness/policy/placement.json")
                && r.text
                    .contains("WHAT R-P JUDGES BY IS A POLICY, NOT SOURCE"),
            "{}",
            r.text
        );
        assert!(
            r.text.contains("[placement policy: ") && r.text.ends_with("[mechanical]"),
            "{}",
            r.text
        );
    }
}

#[cfg(test)]
mod description_tests {
    use super::*;
    use serde_json::json;

    /// One layer: the document a description is stored in, as the interface returns it (a JSON-encoded string).
    fn wrapper(text: &str) -> String {
        json!({"content": [{"content": [{"text": text, "type": "text"}], "type": "paragraph"}], "type": "doc"})
            .to_string()
    }

    /// `layers` wrappers around `text`: the value a record holds after that many write-backs.
    fn nested(layers: usize, text: &str) -> String {
        let mut value = text.to_string();
        for _ in 0..layers {
            value = wrapper(&value);
        }
        value
    }

    fn rule_of(tool: &str, input: &Value) -> Option<&'static str> {
        check(tool, input, &Host::default()).err().map(|r| r.rule)
    }

    #[test]
    fn a_rich_text_write_that_is_the_stored_wrapper_is_refused() {
        // the three spellings the live seam allowed before this rule (the experiment), and the interface's own names
        let stored = wrapper("Definition of Done: refuse a nested description write");
        for (tool, input) in [
            (
                "update_task_description",
                json!({"task_id": "t", "description": stored}),
            ),
            (
                "operately_call",
                json!({"tool": "update_task_description", "arguments": {"task_id": "t", "description": stored}}),
            ),
            (
                "mcp__operately__update_task_description",
                json!({"task_id": "t", "description": stored}),
            ),
            // the all-caps spelling: the inventory is read case-insensitively
            (
                "UPDATE_TASK_DESCRIPTION",
                json!({"task_id": "t", "description": stored}),
            ),
            (
                "MCP__OPERATELY__UPDATE_TASK_DESCRIPTION",
                json!({"task_id": "t", "description": stored}),
            ),
            // an MCP `tools/call` shape: the name beside its arguments
            (
                "call",
                json!({"name": "update_task_description", "arguments": {"task_id": "t", "description": stored}}),
            ),
            // the value as an object rather than as the encoded string
            (
                "update_project_description",
                json!({"project_id": "p", "description": json!({"type": "doc", "content": []})}),
            ),
            // a second layer: the text node holds the wrapper the read returned
            (
                "create_task",
                json!({"name": "n", "description": wrapper(&wrapper("first description"))}),
            ),
            // THE shape that matters most: one text node whose text holds the stored wrapper
            (
                "update_task_description",
                json!({"task_id": "t", "description": json!({"type": "text", "text": stored})}),
            ),
            // a `content` field: the interface's own comment write
            (
                "create_comment",
                json!({"parent_type": "project_task", "resource_id": "r", "content": stored}),
            ),
            (
                "mcp__operately__create_comment",
                json!({"parent_type": "project_task", "resource_id": "r", "content": stored}),
            ),
            // the harness's own record-writing tool: a description inside a task list
            (
                "operately_record_work",
                json!({"what": "tasks", "space_id": "s", "tasks": [{"name": "n", "description": stored}]}),
            ),
            // and its project description
            (
                "operately_record_work",
                json!({"what": "project", "space_id": "s", "name": "n", "description": stored}),
            ),
        ] {
            assert_eq!(rule_of(tool, &input), Some("R-T"), "{tool} :: {input}");
        }
        let r = check(
            "update_task_description",
            &json!({"task_id": "t", "description": stored}),
            &Host::default(),
        )
        .expect_err("a stored wrapper is refused");
        assert!(r.message.contains("[owner-floor R-T]"), "{}", r.message);
        assert!(r.message.contains("peel_description"), "{}", r.message);
        assert!(r.message.contains("description"), "{}", r.message);
    }

    #[test]
    fn the_inventory_is_the_interface_list_and_nothing_else() {
        // 36 interface tools (19 writing a description, 17 writing a content), and the harness's own
        // operately_record_work beside them: 37 entries the floor judges, every name unique, every field one of
        // the two rich-text names.
        assert_eq!(DESCRIPTION_RICH_TEXT_TOOLS.len(), 36);
        assert_eq!(DESCRIPTION_HARNESS_RICH_TEXT_TOOLS.len(), 1);
        assert_eq!(
            DESCRIPTION_RICH_TEXT_TOOLS
                .iter()
                .filter(|(_, f)| *f == "description")
                .count(),
            19
        );
        assert_eq!(
            DESCRIPTION_RICH_TEXT_TOOLS
                .iter()
                .filter(|(_, f)| *f == "content")
                .count(),
            17
        );
        let mut names: Vec<&str> = DESCRIPTION_RICH_TEXT_TOOLS
            .iter()
            .chain(DESCRIPTION_HARNESS_RICH_TEXT_TOOLS.iter())
            .map(|(n, _)| *n)
            .collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before, "the inventory repeats a name");
        // the reads the review named are NOT in it
        for read in [
            "get_link",
            "get_task",
            "list_tasks",
            "get_document",
            "update_task_name",
            "list_projects",
        ] {
            assert_eq!(rich_text_field(read), None, "{read}");
        }
        // and the writes are
        assert_eq!(rich_text_field("update_task_description"), Some("description"));
        assert_eq!(rich_text_field("UPDATE_TASK_DESCRIPTION"), Some("description"));
        assert_eq!(rich_text_field("create_comment"), Some("content"));
        assert_eq!(rich_text_field("operately_record_work"), Some("description"));
        assert_eq!(rich_text_field("mcp__operately__create_task"), None);
    }

    #[test]
    fn the_effective_tool_name_decides_in_both_directions() {
        let stored = wrapper("Definition of Done: refuse a nested description write");
        // a read whose own fields name a write: the carried name decides, so the call is judged as that write
        assert_eq!(
            rule_of(
                "get_task",
                &json!({"task_id": "t", "tool": "update_task_description", "description": stored})
            ),
            Some("R-T")
        );
        // a write whose own fields name a read: the carried name decides, so the call passes
        assert_eq!(
            rule_of(
                "update_task_description",
                &json!({"task_id": "t", "tool": "get_task", "description": stored})
            ),
            None
        );
        // the harness's prefix is stripped, whatever its casing
        assert_eq!(
            rule_of(
                "mcp__operately__update_task_description",
                &json!({"task_id": "t", "description": stored})
            ),
            Some("R-T")
        );
        assert_eq!(
            rule_of(
                "MCP__OPERATELY__UPDATE_TASK_DESCRIPTION",
                &json!({"task_id": "t", "description": stored})
            ),
            Some("R-T")
        );
        // a name the interface does not offer is not judged: the interface's own list is the rule
        assert_eq!(
            rule_of(
                "updateTaskDescription",
                &json!({"task_id": "t", "description": stored})
            ),
            None
        );
        assert_eq!(
            rule_of(
                "tasks_update_description",
                &json!({"task_id": "t", "description": stored})
            ),
            None
        );
        // the runtime's own file tools, in every spelling, are allowed: a file write touches no interface record
        for tool in [
            "write",
            "edit",
            "multiedit",
            "notebookedit",
            "apply_patch",
            "write_file",
            "edit_file",
            "create_file",
            "apply-patch",
        ] {
            assert_eq!(
                rule_of(
                    tool,
                    &json!({"path": "/repo/work/notes.md", "content": "text", "description": stored})
                ),
                None,
                "{tool}"
            );
        }
    }

    #[test]
    fn every_read_passes_even_when_its_input_carries_a_wrapper() {
        // the review's false refusal: a read whose input carries a description holding a wrapper
        let stored = wrapper("Definition of Done: 3 tests pass");
        for (tool, input) in [
            ("get_task", json!({"task_id": "t", "description": stored})),
            (
                "list_tasks",
                json!({"project_id": "p", "description": stored}),
            ),
            (
                "search_full_text",
                json!({"query": "x", "description": stored}),
            ),
            (
                "get_document",
                json!({"document_id": "d", "description": stored}),
            ),
            // a wrapper call that names a read
            (
                "operately_call",
                json!({"tool": "get_task", "arguments": {"task_id": "t", "description": stored}}),
            ),
            // a tool this floor's inventory does not know is not judged (the interface's own list is the rule)
            ("some_tool", json!({"description": stored})),
            // the read the review named: get_link carries no description argument at all
            ("get_link", json!({"link_id": "l", "description": stored})),
            // the runtime's own file tools are not the interface's record
            (
                "write",
                json!({"path": "/repo/work/notes.md", "description": stored}),
            ),
            (
                "edit",
                json!({"file_path": "/repo/work/notes.md", "description": stored}),
            ),
        ] {
            assert_eq!(rule_of(tool, &input), None, "{tool} :: {input}");
        }
    }

    #[test]
    fn plain_text_a_mention_of_the_shape_and_other_fields_pass() {
        for (tool, input) in [
            (
                "update_task_description",
                json!({"task_id": "t", "description": "Definition of Done: 3 tests pass"}),
            ),
            (
                "update_task_description",
                json!({"task_id": "t", "description": ""}),
            ),
            // the shape quoted as prose, not as the value
            (
                "update_task_description",
                json!({"task_id": "t", "description": "never write back the stored {\"type\":\"doc\"} wrapper"}),
            ),
            // a wrapper with a text prefix is not the value
            (
                "update_task_description",
                json!({"task_id": "t", "description": format!("prefix {}", wrapper("x"))}),
            ),
            // JSON that is not a document
            (
                "update_task_description",
                json!({"task_id": "t", "description": "{\"a\":1}"}),
            ),
            // a schema-shaped object is not a wrapper
            (
                "update_task_description",
                json!({"task_id": "t", "description": {"type": "string", "description": "a field"}}),
            ),
            // a node shape with no text in it
            (
                "update_task_description",
                json!({"task_id": "t", "description": "{\"type\":\"paragraph\"}"}),
            ),
            // no description at all
            (
                "update_task_name",
                json!({"task_id": "t", "name": "a name"}),
            ),
            // another rich-text field beside the tool's own is not judged (the stated limit)
            (
                "update_task_description",
                json!({"task_id": "t", "description": "plain", "content": wrapper("a comment body")}),
            ),
            (
                "create_comment",
                json!({"parent_type": "project_task", "resource_id": "r", "content": "plain", "description": wrapper("a description")}),
            ),
            (
                "update_space",
                json!({"space_id": "s", "mission": wrapper("a mission")}),
            ),
            // an `arguments` field that arrives as a JSON-encoded string (the stated limit)
            (
                "operately_call",
                json!({"tool": "update_task_description", "arguments": json!({"task_id": "t", "description": wrapper("x")}).to_string()}),
            ),
        ] {
            assert_eq!(rule_of(tool, &input), None, "{tool} :: {input}");
        }
    }

    #[test]
    fn the_wrapper_classifier_reads_the_shapes_and_only_the_shapes() {
        for wrapper_value in [
            json!({"type": "doc", "content": []}),
            json!({"content": [{"content": [{"text": "x", "type": "text"}], "type": "paragraph"}], "type": "doc"}),
            // the outer type key absent
            json!({"content": [{"type": "paragraph", "content": [{"type": "text", "text": "x"}]}]}),
            // a fragment of nodes, and one node on its own
            json!([{"type": "paragraph", "content": [{"type": "text", "text": "x"}]}]),
            json!({"type": "text", "text": "x"}),
            json!({"type": "paragraph", "content": [{"type": "text", "text": "x"}]}),
            // the shape that matters most: a text node whose text holds the stored wrapper
            json!({"type": "text", "text": wrapper("first description")}),
            // an array of encoded wrapper strings, and a content that is one node object
            json!([wrapper("x")]),
            json!({"content": {"type": "paragraph", "content": [{"type": "text", "text": "x"}]}}),
            // a node type outside the closed list of the first cut
            json!([{"type": "table", "content": [{"type": "text", "text": "x"}]}]),
            // the wrapper's own key casing is not an escape, and neither is the type's value casing
            json!({"TYPE": "doc", "content": []}),
            json!({"Type": "doc", "content": []}),
            json!({"type": "DOC", "content": []}),
            json!({"type": " doc ", "content": []}),
            json!({"type": "text", "Text": "x"}),
            // the encoded-string spelling, and one JSON-string layer over it
            json!(wrapper("x")),
            json!(json!(wrapper("x")).to_string()),
        ] {
            assert!(is_description_wrapper(&wrapper_value), "{wrapper_value}");
        }
        for plain in [
            json!("a plain description"),
            json!(""),
            json!({"a": 1}),
            json!({"type": "string"}),
            json!({"type": "paragraph"}),
            json!({"type": "string", "description": "a schema field"}),
            json!([1, 2, 3]),
            json!("never write back the stored {\"type\":\"doc\"} wrapper"),
            json!(null),
        ] {
            assert!(!is_description_wrapper(&plain), "{plain}");
        }
    }

    #[test]
    fn the_helper_peels_and_says_when_it_could_not_finish() {
        // not a wrapper: unchanged, so a caller can hand it any description it read
        let plain = peel_description("Definition of Done: 3 tests pass");
        assert_eq!(plain.text, "Definition of Done: 3 tests pass");
        assert_eq!(plain.layers, 0);
        assert!(plain.complete);
        assert_eq!(peel_description("").text, "");

        // one layer, and the shape that matters most: a text node holding the stored wrapper
        let one = peel_description(&wrapper("Definition of Done: 3 tests pass"));
        assert_eq!(one.text, "Definition of Done: 3 tests pass");
        assert_eq!(one.layers, 1);
        assert!(one.complete);
        let node = peel_description(
            &json!({"type": "text", "text": wrapper("first description")}).to_string(),
        );
        assert_eq!(node.text, "first description");
        assert!(node.complete);

        // several layers, up to the bound
        for layers in [2usize, 3, 7, 8] {
            let peeled = peel_description(&nested(layers, "first description"));
            assert_eq!(peeled.text, "first description", "{layers} layers");
            assert!(peeled.complete, "{layers} layers must complete");
        }

        // PAST the bound the helper says so instead of handing back a wrapper as if it were plain text
        let nine = peel_description(&nested(9, "first description"));
        assert!(
            !nine.complete,
            "nine layers cannot be peeled in eight rounds"
        );
        assert!(
            is_description_wrapper(&Value::String(nine.text.clone())),
            "the text it returns is still a wrapper: {}",
            nine.text
        );
        // what a lane does with that: peel again, and the next round finishes
        let again = peel_description(&nine.text);
        assert!(again.complete);
        assert_eq!(again.text, "first description");

        // the measurement the review asked for: what the helper returns past the bound, in bytes
        // (`RT_PEEL_REPORT=1 cargo test ... -- --nocapture` prints one line per depth)
        for layers in [9usize, 10, 12, 16, 20] {
            let peeled = peel_description(&nested(layers, "first description"));
            assert!(
                !peeled.complete,
                "{layers} layers cannot complete in eight rounds"
            );
            assert!(
                is_description_wrapper(&Value::String(peeled.text.clone())),
                "{layers} layers must still be a wrapper"
            );
            if std::env::var_os("RT_PEEL_REPORT").is_some() {
                println!(
                    "peel layers={layers} peeled={} text_bytes={} complete={}",
                    peeled.layers,
                    peeled.text.len(),
                    peeled.complete
                );
            }
        }

        // several text nodes are joined with a newline, in document order
        let two_paragraphs = json!({
            "type": "doc",
            "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "first"}]},
                {"type": "paragraph", "content": [{"type": "text", "text": "second"}]}
            ]
        })
        .to_string();
        assert_eq!(peel_description(&two_paragraphs).text, "first\nsecond");
        // an object value that is not a wrapper is left alone
        assert_eq!(peel_description("{\"a\":1}").text, "{\"a\":1}");
    }

    #[test]
    fn the_r_t_rule_text_states_the_bounds_the_read_gate_and_the_limits() {
        let t = RULES.iter().find(|r| r.0 == "R-T").unwrap().2;
        assert!(t.contains("every read passes"), "{t}");
        assert!(t.contains("32 levels"), "{t}");
        assert!(t.contains("8 levels"), "{t}");
        assert!(t.contains("7 times over"), "{t}");
        assert!(t.contains("8 times over"), "{t}");
        assert!(t.contains("complete"), "{t}");
        assert!(t.contains("peel_description"), "{t}");
        assert!(t.contains("KNOWN LIMIT"), "{t}");
        assert!(t.contains("tests/r_t_table.tsv"), "{t}");
        // the text says what the code does: the effective name, the inventory, and the check beside it
        assert!(t.contains("EFFECTIVE tool name decides"), "{t}");
        assert!(t.contains("2026-12-24"), "{t}");
        assert!(t.contains("36 interface tools"), "{t}");
        assert!(t.contains("19 writing a `description`, 17 writing a `content`"), "{t}");
        assert!(t.contains("operately_record_work"), "{t}");
        assert!(t.contains("description_tool_inventory_check.py"), "{t}");
        assert!(t.contains("a COPY of that reading"), "{t}");
        // and the runtime's own file tools are allowed with the reason stated, so a reader knows it is a decision
        assert!(t.contains("a file write does not touch one"), "{t}");
        let c = constraints();
        let r = c.iter().find(|x| x.id == "R-T").unwrap();
        assert_eq!(r.rank, 0);
        assert_eq!(r.check.as_deref(), Some("owner:R-T"));
        assert!(r.text.contains("[mechanical]"), "{}", r.text);
    }
}
