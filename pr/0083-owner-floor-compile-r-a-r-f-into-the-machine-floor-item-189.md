# PR #83: owner floor: compile R-A..R-F into the machine floor (item 189)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-05T09:56:55Z
- Merged: 2026-12-05T10:44:21Z
- Closed: 2026-12-05T10:44:21Z
- URL: https://github.com/webfold-ai/telos/pull/83
- Head: feature/owner-floor-189 @ c50754d95f78ca524db98a9d8d1be980c1e98048
- Base: main

## Body

## Item 189: the owner's corrections R-A..R-F compiled into the telos machine floor

`telos-harness/src/owner_floor.rs`: pure rules over `(tool, input, Host)`; `Host` is injected so tests are deterministic; `Host::from_env` reads `TELOS_WORKSTATION=1` (or the hostname in `TELOS_WORKSTATION_HOSTS`), `TELOS_LOCAL_SESSION_CAP` (default 1), `TELOS_LEAD_SESSION=1`, and the marker `~/.local/state/telos/lead-session`. Called from `telos-hook gate` (Claude Code PreToolUse) and `telos-hook check-for-pi` (Pi and Peregrine via the governance extension) BEFORE any harness state is read and not behind `TELOS_HARNESS_GATE=off`. Also delivered as constraints by `harness_generate`: mechanical rules rank 0 with `check: owner:R-x`, advisory rules rank 1, each text ends `[mechanical]` or `[advisory]`.

| rule | enforcement | what is refused |
|---|---|---|
| R-A reporting | MECHANICAL lint | outbound `orca orchestration send|reply|ask` / `orca bot item comment` text that mentions a slip without a cause, a next action and an absolute time (`HH:MM` + zone word, or an ISO date). Reading status from instruments first is advisory |
| R-B no idle | ADVISORY | nothing is observable by a hook |
| R-C workstation | MECHANICAL | on the workstation: cargo, cargo-*, rustc, rustup, nix*, docker, podman, wget, `curl -o/-O`, `git clone`, also inside `sh -c`. Allowed: ssh, scp, rsync, cargo-slot, box-run, lane-status, orca, gh, git (non-clone), pct/qm. Over-cap local sessions: tools (Bash/Edit/Write) of a non-lead session are refused; with no lead designated the cap refuses nobody (cannot lock out every session). Running `memoryfold-mcp`/`memoryfold_mcp` directly is refused on any host. It does NOT stop a session process from spawning: that is Orca admission (below) |
| R-D decide | ADVISORY | no hook can judge a question |
| R-E CT/VM limits | MECHANICAL | `pct|qm create|clone` (also inside an ssh string) without numeric `--cpuunits`, `--cpulimit` and `--memory` |
| R-F no memory stores | MECHANICAL for config writes | Edit/Write of a harness config (`settings.json`, `.mcp.json`, `config.toml`, ...) that adds an MCP server entry named `memory*`/`memoryfold*`; `claude|codex mcp add memory*`. Other store creation is advisory |

### Executed on CT591 (flock a server path (removed), -j2; nothing on the workstation)
Tree = this branch overlaid on the #82 tree (conduit path deps need the private git cargo home). `cargo test --no-fail-fast -p telos-harness -p telos-hook`: the 10 `owner_floor::tests::*` pass (one table per mechanical rule: workstation allowed/refused incl. cluster ssh and `sh -c`; inert off the workstation; session cap with lead exempt, no-lead and at-cap cases; sidecar; R-E flag table incl. ssh-quoted; R-A each missing part refused; R-F JSON, TOML, other file, `mcp add`; constraints delivered with advisory/mechanical labels; tokenizer), telos-harness lib 61 passed, telos-hook 20+17+3 passed. End to end through the built binary (`telos-hook gate`, stdin payload): `cargo build --release` with `TELOS_WORKSTATION=1` -> exit 2 `[owner-floor R-C]`; `ssh root@a fleet host (name removed) a guest (id removed) -- cargo build` -> exit 0; same cargo command with `TELOS_WORKSTATION=0` -> exit 0; `pct create 700 t` -> exit 2 `R-E`; `orca orchestration send --body "slip: late"` -> exit 2 `R-A`; Edit adding `"memoryfold": {"command":...}` to `settings.json` -> exit 2 `R-F`. One unrelated failure: `git_path_classification::permission_denied_prefixes_fail_closed` (CT591 runs as uid 0, which ignores 0o700).
NOT done / limits: the session-cap count is processes named claude|codex|pi|opencode in /proc (a heuristic) and is not executed with real sessions; Codex has no `telos-hook` entry in `~/.codex/config.toml` today, so Codex is covered only after the owner adds a PreToolUse hook running `telos-hook gate`; nothing here edits `~/.claude`, `~/.codex` or Orca. Commands built by `$(...)`, variables or scripts are not expanded by the tokenizer.

### Orca admission (stablyai/orca main 7e66bc63, read-only)
Terminal-count cap (a config the owner can set, not mine to write): env `ORCA_DAEMON_MAX_HOST_TERMINALS` (`src/main/daemon/admission/host-terminal-policy.ts:115`) or `~/.orca/host-settings/<first 16 hex of sha256("linux:"+machine)>/terminals.json` = `{"schemaVersion":1,"maxTerminals":N}` (:19-47); default 256 (`host-terminal-ledger.ts:23`). It caps terminals, not agent sessions or memory. A per-session sidecar RSS budget has no setting: nearest point `admission/daemon-process-growth-monitor.ts:50` (reports descendant growth without killing, limits at `:62`); the exact upstream change is an RSS term in those limits plus a spawn refusal in the host terminal ledger. Owner: Hubert, upstream PR to stablyai/orca.

Co-authored with Claude Sonnet 5.5. 🤖 Generated with [Claude Code](https://claude.com/claude-code)


### Review fixes (independent review 358bb672; same branch, executed on CT591)
- F1 session count: Claude Code runs as `.../claude/versions/<ver>`, so `/proc/*/comm` is the version string and the old count was 0 for exactly the sessions that matter. Now counted by exe path (`/claude/versions/`), `comm == claude`, or `--output-format stream-json` in cmdline; codex/pi/opencode by `comm`. Test: a fake /proc tree with comm `2.1.332` and an exe path.
- F2 lockout: the lead marker `~/.local/state/telos/lead-session` holds the lead's PID and only counts while that PID is alive (a stale marker designates nobody, so the cap refuses nobody); this process is the lead when that PID is an ancestor (or `TELOS_LEAD_SESSION=1`). An over-cap non-lead session can always run `orca`, `orca-ide`, `ssh`, `scp` and `kill` (so it can close sessions and reach the cluster). Tests: stale marker, ancestry, allowed/refused commands.
- F3 `cargo-slot` / `cargo-slot2` build ON the workstation (they only gate memory): refused like cargo; the rule text no longer names cargo-slot as a cluster route. Cluster routes: ssh to CT591/CT597/the build box, `box-run` (runs on the box), `pct exec` over ssh.
- F4 `pct|qm clone` takes none of the limit flags, so a clone must be chained with `pct set|qm set --cpuunits N --cpulimit N --memory N` in the SAME command; the refusal says so. `create` is unchanged.
- F5 R-A now reads the CONTENT of `--body-file/--text-file/--question-file` (64 KiB bound; `-` and unreadable files are not linted). Slip markers tightened: slip/slipped/slips/slipping or phrases naming a missed or late target; a bare `delay`/`delayed` is not a slip.
- F6 R-F: a `"memory*"` key must open an object whose first field is a server field (`command|url|type|args|transport`); an unrelated `"command"` (hook entries) no longer triggers. Shell writes (`>` redirect into, `tee`, `sed -i`, `jq`, `cp`, `mv`, `perl` on a known harness settings file) naming a memory* server are refused.
- F7 decision: EXTEND, and say what is still not covered. `timeout`/`sudo`/`stdbuf` join `nice`/`env`/`time`; package installs (`pip`, `pip3`, `pipx`, `uv`, `npm`, `pnpm`, `yarn`, `bun`, `npx`), `git clone` and `gh repo clone` are refused. The rule text states it is a classifier, NOT a complete gate: not covered are `git fetch|pull`, commands built by `$(...)`, variables or scripts, and interpreters other than sh/bash/zsh `-c`.
Executed on CT591 (flock, -j2): `cargo test --no-fail-fast -p telos-harness -p telos-hook`: telos-harness lib 69 passed (19 `owner_floor::tests::*`, one per fix plus the original rules), telos-hook 20+17+5 passed; the only failure is the pre-existing `git_path_classification::permission_denied_prefixes_fail_closed` (CT591 runs as uid 0, so a 0o700 directory does not deny it; not changed here, not re-run as non-root). The cap with real running sessions is still not exercised end to end.


### Re-check residuals (358bb672; executed on CT591, telos-harness lib 73 passed)
- R1: the cmdline fallback is dropped (the exe-path rule finds every Claude process); `orca-provider-exec` is also excluded explicitly by comm and argv0. Test: a fake /proc with two real Claude processes plus wrappers (by comm, by argv0 path, with a Claude exe path, and a plain `node claude --output-format stream-json`) counts 2.
- R2: an over-cap non-lead session may run only `ssh`, `scp`, `kill` and these orca/orca-ide subcommands: `status`, `list`, `agent close|stop|status|list|read|show`, `terminal close|stop|list|read|show|status`, `worktree ps|list|show`, `bot item|work|chats list|show`, `orchestration check|reply|ask|send`. `orchestration worker-start`, `agent launch`, `terminal create`, `worktree create` are refused over the cap (tested, also chained after an allowed command). PID reuse: a bare-PID lead marker must still be an agent process; a marker `<pid> <starttime>` must match field 22 of `/proc/<pid>/stat` (tested: reused bash pid, mismatching starttime).
- R3: stated in the R-A rule text as a KNOWN LIMIT: a `--body-file` written earlier in the SAME shell command does not exist when the hook runs, so it is not linted then (it is linted when a later command names it). Test asserts the text and the behaviour. No code change.


### Last small fixes (358bb672; CT591, telos-harness lib 73 passed)
- Over the cap, `orca orchestration send` is exempt only with `--type status` or `--type reply` (also `--type=...`); `ask`, a handoff or question send, and a send with no type are refused (a handoff re-opens and wakes a worker). Tests for both lists.
- Wrapper detection no longer relies on the full `comm` (the kernel truncates it to 15 bytes, `orca-provider-e`): it matches the truncated comm, the basename of either of the first two argv words, and the exe basename. Fixtures cover the truncated comm, the node-run wrapper and an exe named `orca-provider-exec`.

## Reviews (3)

### Review by yokoszn - COMMENTED - 2026-12-05T10:02:11Z

Independent read-only review (Hubert, not the author) of telos PR #83 at head 79b4e4ccd1… (owner_floor.rs + wiring). **I built and ran nothing from this PR** (the author's CT591 evidence is theirs). What I did execute is host/Proxmox facts below. Verdict: **mechanical rules R-A/R-C(commands)/R-E/R-F(Edit/Write) are real refusals in code, advisory R-B/R-D are labelled; but R-C's session cap is blind to Claude Code on this host and R-E refuses every clone; three more gaps.**

Checked by reading (each rule is a pure function with injected `Host`; mechanical = rank 0 + `check`, advisory = rank 1 + `[advisory]`, test `the_rules_are_delivered_as_constraints_and_say_which_are_advisory`):
- R-C commands: segments/quotes are parsed, `ssh host 'cargo build'` and `rsync`, `gh`, `git status`, `box-run` stay allowed; `sh|bash|zsh -c '...'` is recursed (depth 2); `FOO=1 nice cargo build` is seen through; `git clone`, `curl -o|-O`, `wget`, `docker`, `nix*`, `cargo*`, `rustc` refused only on a workstation host. Lead/no-marker logic (cap refuses nobody without a lead marker) is as the tests say.
- R-E: whole command text scanned incl. quotes, flags must carry a number.
- R-F: Edit/Write to an MCP config path with a `memory*` server entry, and `claude|codex mcp add memory*`.

Findings (F1 executed here, the rest read):
F1 (EXECUTED) the session cap cannot see Claude Code on this workstation. `count_local_sessions` counts /proc/*/comm in {claude, codex, pi, opencode}. On this host the Claude Code agent processes are the versioned binary `…/claude/versions/2.1.332`, so their `comm` is `2.1.332`: `ps -eo comm` here shows 11 × `2.1.332`, 0 × `claude`, 1 × `pi`. The count is therefore ~1, `local_sessions > cap(1)` never holds, and the cap silently fails open for the sessions that cause the RAM problem (the unit tests inject `local_sessions`, so they cannot catch it). Count by exe path / argv (`.../claude/versions/`) or by `--output-format stream-json`.
F2 lockout risk once F1 is fixed: `lead_marked` is true if the marker FILE exists OR `TELOS_LEAD_SESSION=1`, but `is_lead` is per-process env. A stale marker with no running lead (or a lead restarted without the env) makes every session a non-lead; over the cap, every Bash/Edit/Write is refused, including the commands needed to close sessions (R-C applies to all shell tools), so only a human can recover. Bind the marker to a live pid/session, expire it, or always allow `orca`/session-closing commands.
F3 `cargo-slot2`: the real wrapper installed here is `cargo-slot2` (~/.claude/bin), not `cargo-slot`. `CLUSTER_TOOLS` lists `cargo-slot` exactly, so `cargo-slot2 ...` hits the `n.starts_with("cargo-") => refused` arm. Also the rule text names `cargo-slot` as a cluster route, but cargo-slot builds ON the workstation (it only gates memory): it contradicts "no cargo on the workstation". Decide which, and fix the list or the text.
F4 R-E refuses every `pct|qm clone`: executed on a fleet host (name removed) (`pct help clone`, `qm help clone`): neither accepts --cpuunits/--cpulimit/--memory (0 of 3), `pct|qm create` accept all three. A bare clone therefore cannot satisfy the rule and the message ("pass --cpuunits ... --memory") is impossible to follow; it passes only if a `pct set --cpuunits … --cpulimit … --memory …` is chained in the same command text. Say so in the message, or check `set` after clone.
F5 R-A does not bite the normal path: `lint_report` reads only `--body|--text|--question|--subject` (inline), not `--body-file|--text-file`, which is how long reports are sent here. Also any report containing the words delay/delayed/missed/slip must carry cause + next action + clock, a plain-English false-positive risk ("TCP delay").
F6 R-F is Edit/Write + `claude|codex mcp add` only: `echo/jq/sed -i` into settings.json passes. False positive: a `"memory…"` key plus a `"command"` anywhere in the same edit (hooks use "command") is treated as a memory MCP entry.
F7 R-C text vs check: the text says "vendor, fetch, clone or download" but `git fetch/pull`, `gh repo clone`, `pip/npm/bun install` and `timeout/sudo cargo` (wrappers not seen through) are not refused. Label it a classifier, not a gate, or extend.
ssh-to-cluster false positives: none found in the tests or by reading (`ssh`/`rsync`/`scp` are exempt and quoted remote commands are one word); the one real false positive is F3.
Not run by me: the telos test suites, the hook binary, any rule against live tool calls.

### Review by yokoszn - COMMENTED - 2026-12-05T10:16:08Z

Independent read-only re-check (Hubert) of telos PR #83 at head 289983a671… against my earlier findings. **I compiled and ran none of the PR's tests**; what I executed is two checks of this host against the new rules' logic (below). Author's evidence (CT591: telos-harness 69 passed incl. 19 owner_floor) is theirs.
- F1 (session cap blind to Claude Code): FIXED in logic. `is_agent_process` now matches `comm` in {claude,codex,pi,opencode} OR `exe` containing `/claude/versions/` (or ending `/claude`) OR a cmdline carrying `--output-format stream-json` and `claude`. Executed on this workstation: the old comm rule counts 1; the new exe-path rule counts 12 Claude processes (+1 pi). NEW FINDING on the fallback: it also matches Orca's `orca-provider-exec` wrapper processes, whose command lines carry the claude path and `--output-format stream-json`: `ps` here shows 20 such wrappers (two per session) besides the 10 `2.1.332` processes. Counting them, the cap sees about 33 sessions instead of about 13, so it fires about 2.5x early (a non-lead session is locked out at a cap that real sessions have not reached). Drop the cmdline fallback or exclude `orca-provider-exec`; the exe-path rule already finds every Claude process here.
- F2 (lockout / stale marker): FIXED in code (read). The marker now holds a PID and counts only while `/proc/<pid>` exists; a session is the lead only if that PID is one of its ancestors; a stale marker designates nobody so the cap refuses nobody. Over the cap, commands made only of `orca`, `orca-ide`, `ssh`, `scp` or `kill` still run. Remaining: the exemption is whole-command-name, so an over-cap non-lead session can still run `orca orchestration worker-start ...` (spawn more sessions) or `ssh` anything; narrow `orca` to the closing/inspecting subcommands. PID reuse can make a dead marker look alive (rare).
- F3 (cargo-slot/cargo-slot2): FIXED: both are refused like cargo, with a message that they build on the workstation (consistent with the rule text now).
- F4 (clone needs limits it cannot take): FIXED in the message: `pct|qm clone` must be chained with `&& pct set <id> --cpuunits N --cpulimit N --memory N` in the same command (read the code and message; the chained-accept path not executed).
- F5 (report lint): FIXED: `--body-file`, `--text-file`, `--question-file` are read (bounded to 64 KiB) as well as inline flags; a bare `delay`/`delayed` is no longer a slip (needs slip/slipped or a phrase like "missed the target", "running late"). Residual: a file written earlier IN THE SAME shell command does not exist when the hook runs, so it is not linted (fails open).
- F6 (memory entry): FIXED: JSON needs a `"memory*"` key whose value opens with a server field, so a hook `"command"` elsewhere no longer trips it; shell writes (`>` redirect to a known settings file, tee, sed -i, jq, perl, cp, mv) naming a memory server are caught. It is a command-text classifier (last `>` only), as the PR says.
- F7: wrappers `sudo`/`stdbuf`/`timeout` are seen through; `pip|pip3|pipx install`, `uv install|add|sync|pip|tool`, `npm|pnpm|yarn|bun install|i|add|ci` and `gh repo clone` are refused on the workstation.
Not run by me: the telos test suites, the hook binary, any rule against live tool calls.

### Review by yokoszn - COMMENTED - 2026-12-05T10:36:32Z

Final narrow re-check (Hubert) of telos #83 at 510742ffae…, read-only. **I ran no cargo or test**; the author's CT591 run (telos-harness 73 passed, only the uid-0 test red) is theirs.
- **R1 (session count): FIXED.** `is_agent_process` has no cmdline fallback now; it counts `comm` in {claude, codex, pi, opencode} or an `exe` containing `/claude/versions/` / ending `/claude`. Host check I executed on this workstation with the same rules in shell: 12 processes with a `/claude/versions/` exe + 1 by comm (pi) = about 13 sessions, against 22 `orca-provider-exec` processes that now match nothing (their exe is `orca-provider-exec`). Before: about 33. So your 20-wrapper / 12-session case counts about 12-13. Nit: the explicit exclusion `comm == "orca-provider-exec"` can never match, because Linux truncates `comm` to 15 characters ("orca-provider-e"); the argv0 check is what would catch it. Harmless now since nothing else counts them, but the comment's "excluded by comm" is not true.
- **R2 (over-cap exemption + marker): FIXED with one residual.** `orca`/`orca-ide` over the cap are exempt only for `status|list`, `agent close|stop|status|list|read|show`, `terminal close|stop|list|read|show|status`, `worktree ps|list|show`, `bot item|work|chats list|show`, and `orchestration check|reply|ask|send`; `worker-start`, `agent launch`, `terminal create/split`, `worktree create` and everything else are refused; `ssh`, `scp`, `kill` stay exempt. The lead marker is `"<pid> [<starttime>]"`: with a starttime it must equal field 22 of `/proc/<pid>/stat` (the index arithmetic is right: field 22 = 20th after the `)`); a bare pid must still pass `is_agent_process`; the lead must be an ancestor. Residual: `orchestration send` stays exempt, and a `--type handoff` send to a finished worker re-opens and wakes it (I saw `delivery=reopened ... state=ready` on my own send today), so an over-cap non-lead session can still cause agent work to start through it. Narrow to `--type status|reply` or accept it knowingly.
- **R3 (same-command --body-file): FIXED in text.** The R-A rule text now carries "KNOWN LIMIT: a `--body-file` written earlier in the SAME shell command does not exist yet when the hook runs, so it is not linted then (it is linted when a later command names it)"; a test pins the fail-open.
- Everything from my earlier pass (F2-F7) is unchanged in this file as far as the diff I read goes; I re-read `owner_floor.rs` at this head only for the parts above.
## Merge-ready from my side?
- **#83 (510742ff): yes, no blocking finding.** R1-R3 fixed as above. Two items to take or accept: `orchestration send` over the cap can re-open a worker; the `comm == "orca-provider-exec"` test is dead (15-char comm), harmless.
- **#82 (41aa8b06): yes, no blocking finding**, with the three result-filter limits above recorded as known (the stated one, symlink names, unindented continuation lines). If you want the filter to hold for contents, that is a separate change.
- **#81: I cannot say for this head.** I did not re-read #81 at 9bb94c90; my only check was the earlier body (the Cargo.toml path-dep / `[patch]` disclosure matched what I had found). Treat my merge-ready as #83 and #82 only.
Not run by me: any build or test of the telos crates, the hook binary, live tool calls, or #81's current diff.

## Review comments (0)

## Issue comments (0)
