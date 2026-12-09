# PR #85: R-C: refuse JS test/build runners on the workstation, with the regression table that is the control (item 220)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-06T04:36:59Z
- Merged: 2026-12-06T07:13:44Z
- Closed: 2026-12-06T07:13:44Z
- URL: https://github.com/webfold-ai/telos/pull/85
- Head: yokoszn/telos-r-c-js-220 @ b8257658d0c96d289dba894f62ce62210804a889
- Base: main

## Body

Orca item 220. Worker terminal handle: `structworker_1fd5d61b-1be4-47d0-a990-9015c3ba0156` (dispatch ctx_791cb353a1d0, task task_66c1b81fec25). Base: main at 42fa65c. All numbers are SYNTHETIC (hand-written command payloads, no real tool call); the baseline for every count is current main on the same table.

## What R-C is, and is not (read this first)

**R-C is a guard against accidents, not an access control.** It stops an agent that is simply running `cargo build` or `bun test` on the owner's workstation; it does not stop an agent (or anyone) that is trying to get around it. The open routes, as found by the 358bb672 review of `fdc937d` and not closed by this PR:

- **Launch forms the list does not see:** `env -i /home/ctown/.local/share/claude/versions/<ver> -p x` (the versioned binary path), `setsid env -i claude`, `xargs env -i claude`, `env -S 'SSH_TTY=1 claude'`, `script -qc 'env -i claude'`, `tmux new-session -d 'env -i claude'`, `screen -dm env -i claude`, `systemd-run --user --setenv=SSH_TTY=1 claude`, `systemctl --user set-environment SSH_CONNECTION=1`, `dbus-update-activation-environment`.
- **A child runtime started with other config, so no hook runs at all:** `CLAUDE_CONFIG_DIR=... claude -p`, `claude --bare -p`, `claude --settings '{"env":{"SSH_TTY":"1"}}' -p`, `claude --settings <file> -p`, `pi --no-extensions -p`, `codex --config hooks=[] exec`.
- **Settings and hook-binary edits** (these switch off the whole hook, not just R-C, and belong to a machine floor, not to R-C): editing `~/.claude/settings.json` (rename the hooks block, put `SSH_TTY` in its env block), writing `~/.config/environment.d/*.conf`, `~/.pi/agent/settings.json`, writing over, moving, `chmod -x`, `rm`, or symlinking `~/.local/bin/telos-hook`, `sed -i` on settings.json, `>> ~/.bashrc`.
- **Known classes, unchanged:** here-strings (`bash <<< "cargo build"`), `| xargs -I{} sh -c {}`, `| python3 -c 'os.system(...)'`, `| ssh localhost bash` and `ssh localhost bash <<EOF` (runs locally), commands built by `$(...)`/variables (`echo $(cargo build)`), renamed binaries, interpreters other than sh/bash/zsh -c.

"No agent-reachable opt-out" (round 3) therefore means exactly: nothing the agent puts in its own command line switches R-C off, and the recognition variables are not changed for a direct child launch. Anything beyond that is the machine floor's job.

## Round 4 (Home dispositions; rows red first on `fdc937d`, then the fix; supersedes below where they differ)

- **(a) A `#` comment cannot hide a heredoc.** The tokenizer (`split_segments`) and `split_heredocs` ignore everything after an unquoted word-initial `#` (start of command, after whitespace, `;`, `|`, `&`, `(`). `echo hi # <<EOF` + `cargo build` + `EOF`, `true # it is <<X`, `true # it's <<X`, `ls;# <<EOF`, `true |# <<EOF`, `(# <<EOF`, a comment-only first line: all refused. `echo a#b <<EOF`, `$#` are not comments.
- **(b) Each heredoc resolves its own consumer and follows its pipeline to the end.** `split_heredocs` now returns `Heredoc { line, body, ord, quoted }`; the consumer is the segment holding the `ord`-th `<<` word (`bash 3<<EOF` included), and the check follows `|` segments to the end of that pipeline (`cat <<EOF | tee x | bash`, `cat <<A | cat >/dev/null; bash <<B`, `cat <<A && bash <<B`). `;`, `&&`, `||`, `&` end the pipeline. `ssh box bash <<EOF`, `cat <<EOF | tee x | ssh box bash` stay data.
- **(c) Prose strings are commands only for shell-like tools or under an explicit command key.** A bare string input, and strings under `script`, `args`, `input`, `arguments`, `params` (and a JSON string holding such an object), count as a command only when the tool name is shell-like (`*bash*|*shell*|*exec*|*terminal*|run_command`). For any other tool only the explicit keys `command`, `cmd`, `shell_command`, `command_line`, `commandLine` count (also nested). A Skill's `args: "next steps are clear and bun test"`, a Workflow's `script` with a `bun test` line, MCP prose such as `node is slow` / `serve the page` / `bun test passed`: allowed. The unknown-shape raw scan is unchanged and still names the shape.
- **(e) Unquoted heredoc delimiter: fixed (small).** When the delimiter is not quoted or backslashed, the local shell expands the body before any consumer sees it, so every `$(...)` (nested) and backtick substitution in the body is checked as a command, whoever reads the body (`ssh box bash <<EOF` with `$(cargo build)` is refused; `<<'EOF'`, `<<"EOF"`, `<<\EOF` bodies stay data; `\$(...)` is escaped, `$((1+2))` and `$5` are not substitutions).
- **(d) Accepted, not fixed: write the script, then run it.** `cat > x.sh <<'EOF'` with `cargo build` as the body, followed by `bash x.sh` (in the same command or a later one) is allowed: the body of a heredoc that does not go to a local shell is data, and R-C does not follow files. This is a consequence of disposition 1 (before it, the body lines were scanned by accident). Recorded as accepted: R-C is a guard against accidents.

Counts (SYNTHETIC; baseline is `fdc937d` on the same rows): `r_c_table.tsv` 668 rows (443 refused, 225 allowed), `r_c_hosts.tsv` 44, `r_c_shapes.tsv` 86 (53 refused, 33 allowed). Red on `fdc937d`: 15 table rows and 7 shape rows (the new rows; the rest already passed). Green now on the build box: telos-harness lib 76, `r_c_table` 5, `r_c_hosts`, `r_c_shapes`, `isolation`, `session_io_floor`, `git_path_classification`; all of `cargo test -p telos-hook` (`r_c_table` 5 and `r_c_shapes` through the real binary). Re-probe receipt: the box-built gate over the 668 table rows, `TELOS_WORKSTATION=1`: 443 `exit=2` all with `[owner-floor R-C]`, 225 `exit=0`, 0 differing; `gate`, the pi seam and in-process `check` agree.

Mutation, round 4 (sed on `owner_floor.rs`, box, against the three tables and the lib tests): 56 mutant runs (35 + 12 + 9) over the new alternatives (comment arms and each of the five word-start characters, consumer ordinal, `contains` vs `starts_with` for the `<<` word, pipeline following, `||` and `&&` counted as pipes, no-consumer fallback, shape key lists (each explicit key, `script`), non-shell bare strings, quoted-delimiter flag for quotes and backslash, substitution scan on/off, backtick, `$(`, nesting, backslash escape, scan only when a shell reads the body). First pass 22 killed of 35; the others were invalid sed (a no-op, a compile error, a mutant that changed nothing) or exposed redundant defences. I added rows (`#` right after `|`, `&`, `(` and at line start; non-shell `command_line` and `commandLine`) and re-ran the redundant pairs: every comment-start mutant is killed once the "no consumer word means scan the body" fallback is also dropped. One mutant survives by design: dropping that fallback ALONE (it is the backstop for the comment arm and for `starts_with("<<")`, each of which is killed together with it). The dead `|&` arm of the separator match was an equivalent mutant (the `&` becomes an empty segment either way), so I deleted it.

What I could NOT run: real codex and opencode hook payloads (item 223), pi's real environment, the full workspace and feature-gated telos-harness tests, a real xrdp/VNC host, the live (installed) gate: the installed `telos-hook` is not replaced by this PR.

---

## Round 3 (Home dispositions, supersedes the opt-out and the counts further down)

Commits, in order: `c84a62a`..`7c599e7` (rounds 1 and 2) then round 3: rows red first, fix second, for each of the three changes. **Order of the dispositions:** heredoc/prose data (disposition 1) is committed BEFORE the opt-out removal and the shape fallback, and everything lands in one merge, so the inverted default never takes effect without the heredoc fix.

1. **Heredoc bodies and quoted prose are data** (rows commit, then `R-C: heredoc bodies are data unless a local shell reads them`). `split_heredocs` strips heredoc bodies (quote aware, `<<-`, several per line, arithmetic `<<` and unterminated bodies are never hidden). A body is scanned only when its consumer is a LOCAL shell (`bash|sh|zsh|dash|ksh|ash|source|.` reading it, or `cat <<EOF | bash`); `ssh box bash <<EOF` and `cat <<EOF | ssh box bash` are remote, so data. Every refused example from the 358bb672 report is a row (cat heredoc with cargo lines to a file, `next we serve`, `serve the page`, `node is slow`, `bun test passed`, indented `bun test`, `vite build is green`, `turbo mode on`, bare `serve`, bare `sass`, orchestration `--body-file - <<'EOF'`). Also: `curl -o /dev/null`, `--output /dev/null`, `-sSo /dev/null`, `-o/dev/null`, `--output=/dev/null` are no longer downloads (a second `-o file` still is). Note: the live secrets floor already refuses some malformed heredocs first (unterminated, `<<` in arithmetic, `<<-`), so those edge cases are unit tests in `owner_floor.rs`, not shared binary rows.
2. **No agent-reachable opt-out, shape (a).** `TELOS_WORKSTATION=0` is gone: it is now just an unknown value (= unset). On a workstation the gate also refuses launching a child agent runtime (`claude codex pi opencode orca orca-ide`) with a scrubbed or changed recognition environment: `env -i`, `env --ignore-environment`, `env -`, `env -u|--unset|--unset=|-uVAR` of `WAYLAND_DISPLAY XDG_SESSION_TYPE SSH_* HOME TELOS_WORKSTATION*`, an assignment of one of them as a prefix, and `export`/`unset` of one. The escape is the cluster (`ssh` to the build box, `box-run`, `pct exec`), which already passes; `cargo-slot` is NOT an escape (it builds on the workstation and stays refused). Shape (b) (a root-owned file read at gate time with owner and mode checks) was not chosen: it needs a new config file and path convention the gate does not have, and (a) closes the hole without it. Still agent-reachable by design: nothing the agent does in its own command can switch R-C off; a config edit can only add `TELOS_WORKSTATION=1`/hosts (more R-C), not remove the default recognition. Rows: `TELOS_WORKSTATION=0 claude|pi|codex|opencode`, `env -i ...`, `env -u WAYLAND_DISPLAY ...` refused; `ssh host ...`, `box-run`, `pct exec`, `env -i ls`, plain `claude -p` allowed; host rows with `=0` now refuse where the workstation is recognised.
3. **Unknown payload shape is not silent.** `check_payload` (used by `gate` and the pi seam) finds the tool name by `tool_name|toolName|tool|name`, the input by `tool_input|toolInput|input|arguments|args|parameters|params` (or the payload itself), and the command by `command|cmd|script|shell_command|command_line|commandLine` as a string, an argv ARRAY (joined with each element quoted), a bare string, a JSON string, or nested (3 levels). Shell-like tool names are `*bash*|*shell*|*exec*|*terminal*|run_command`. If NO shape matches (no tool name, or a shell-like tool with no command key) every string in the raw payload is checked as a command (with the heredoc and prose rules) and the refusal ends with `[unrecognised payload shape: <key paths>; ... add a fixture for this shape]`. `telos-harness/tests/r_c_shapes.tsv` (66 rows, in-process, `gate`, and the pi seam; off the workstation all allowed): array commands (`["bash","-lc","ls && cargo build"]`), `exec_command` with `cmd`, `local_shell`, `run_shell_command`, `tool`/`input`, camelCase, MCP shell tool, nested args, arguments-as-JSON-string, unknown shapes, and allowed ones (ssh remote in an array, heredoc to cat in an array, Read/Edit/Grep/WebFetch tools with runner words in their content). A known shape must refuse WITHOUT the note, so the key lists are tested and not hidden by the fallback. SOURCE of the shapes: Claude Code and pi rows are those runtimes' payloads; every other row is a shape named in the 358bb672 report or built from the key lists. **None is a real codex or opencode capture: those stay item 223.**

Counts (SYNTHETIC; baseline is the previous head `7c599e7` on the same new rows): `r_c_table.tsv` 628 rows (421 refused, 207 allowed), `r_c_hosts.tsv` 44, `r_c_shapes.tsv` 66 (43 refused, 23 allowed). Red on the previous head: 27 table rows (heredoc/curl), 30 table rows plus 3 host rows (opt-out), 21 in-process shape rows and 33 binary shape checks. All green now on the build box (harness lib 76, r_c_table, r_c_hosts, r_c_shapes, isolation, session_io_floor, git_path_classification; telos-hook all).

Mutation, round 3 (sed on `owner_floor.rs`, run on the build box against the three tables and the lib tests): 86 mutants (heredoc consumers, pipe-into-shell, arithmetic, `<<-`, quote awareness, `/dev/null` branches, each recognition variable, each agent runtime, each `env` scrub form, export/unset, every command key, input key, tool key, shell-like name, argv join and quoting, JSON string, depth, fallback conditions, annotation). First pass: 75 killed, 11 survived; I added rows (tool-name keys, bare string, SSH_CLIENT/SSH_TTY, `env -uVAR`, apostrophe argv) and 5 of them were then killed (including a curl-cluster mutant whose first sed was too broad and hung the heredoc loop; redone with a narrow sed). 6 survive and are equivalent or redundant: `heredoc no operator word` and `arithmetic guard dropped` (each is the other's backstop: both dropped together is killed), `<<<` not excluded (an empty delimiter is ignored), `fallback scans the tool name too` (a tool name is never a runnable word), `check_payload ignores input keys` (the nested-key lookup finds them anyway), `edit tools scanned by the fallback` (a non-shell tool name is already known). The round-1/2 mutation counts below (147 and 25) were measured at `2290d14`; the `TELOS_WORKSTATION=0` mutant of that set no longer exists.

What I could NOT run: the real codex and opencode hooks and payloads (item 223), pi's real environment, `cargo-slot`, the full workspace tests and the feature-gated telos-harness tests, a real xrdp/VNC host. The re-probe receipt below is from the box-built gate with synthetic payloads.

---

## Problem

The owner-floor rule R-C (`telos-harness/src/owner_floor.rs`) refused `bun install`, `npm install`, `npx`, `pnpm install`, `cargo` and `git clone`, but allowed `bun test|run test|run check|run build`, `npm test`, `node x.js`, `yarn build`. A worker ran a full bun test, check and build on the workstation and nothing stopped it. Same class as push-scope missing seven spellings of `git add -A`: a rule covered one command family and not its siblings. A second hole found in review: R-C was only active where `TELOS_WORKSTATION=1` was exported (`~/.claude/settings.json` sets it for Claude Code; the codex config, the pi settings and opencode set nothing), so on pi, codex and opencode the OOM was the default.

## 1. Why the live gate and the synthetic harness disagreed on curl

`telos-hook gate` is two layers: R-C (stateless, always on), then the harness gate, which refuses any non-read-only command when the session key has no harness (`curl` is not read-only). Both exit 2. With a harness: `curl -s url` exit 0, `curl -o x url` exit 2 `[owner-floor R-C]`, `bun test` exit 0. With no harness: `curl -s` and `bun test` both exit 2 `[harness] blocked (no-harness)`. The in-crate tests call `owner_floor::check` with an injected `Host`, so they exercised R-C only, and the probe held a harness. Fix: `telos-hook/tests/r_c_table.rs` runs the table through the real binary with a pinned environment, requires the `[owner-floor R-C]` tag on every refusal, and runs each row through `gate`, `harness check --runtime pi` and in-process `check`; a divergence test fails if they disagree; `a_stateful_layer_cannot_masquerade_as_the_rule` pins the curl case.

## 2. The rule

- R-C refuses every JS runner (`JS_RUNNERS`: bun, bunx, npm, pnpm, pnpx, yarn, corepack, node, deno, tsx, ts-node, vitest, jest, tsc, eslint, next, vite, webpack, rollup, esbuild, svelte-check, vue-tsc, wrangler, nodemon, prisma, drizzle-kit, postcss, tailwindcss, sass, pm2, knip, vitepress, docusaurus, serve, http-server, concurrently, npm-run-all, tsserver and the rest) unless `--help`, `-h`, `--version` or `-v` is the ONLY argument (review round 1: `grunt -v build`, `npm -v test` are runs; `ava -v` and `grunt -v` are `--verbose`, so `-v` is not a version flag for those two). `ssh root@host bun test`, `box-run`, `pct exec` stay allowed. Every pre-existing refusal is kept.
- Also fixed (found by the rows, several red for cargo too): wrapper options with values (`timeout -s KILL 30`, `env -u FOO`, `time -f`, `stdbuf -o L`, `exec -a`, `ionice -c idle`), group openers `( { !`, redirections, `bash -lc`/`sh -ec`/`dash|ksh|ash -c`/`eval`, curl short-flag clusters (`-sSLo`, `-sO`), and `command -v x` is a lookup.
- Behaviour changes to review: `npm run build --help` is now refused (an old unit test allowed it); `command -v cargo` is no longer refused.

## 3. Default flipped: R-C is ON on a recognised workstation, OFF on servers (review round 2, Home decision)

`Host::from_env` now builds `Signals` and calls `recognise` (pure, tested with injected signals). Order: `TELOS_WORKSTATION=1` forces on; a hostname in `TELOS_WORKSTATION_HOSTS` is on; otherwise ON iff a desktop session (`WAYLAND_DISPLAY`, or `XDG_SESSION_TYPE` x11|wayland) AND not an ssh session (`SSH_CONNECTION|SSH_CLIENT|SSH_TTY`) AND (the owner home layout `$HOME/orca/workspaces` is a directory OR an ancestor process runs from an Orca desktop AppImage mount `/.mount_orca`). Anything else, including every host with no display session, is OFF. Every R-C refusal now ends with `[R-C is active here: <reason>]`, so exit 2 is attributable (forced on / host list / default desktop recognition).

HAZARD found by probing real hosts (read-only, nothing installed on them): CT117 `a fleet host (name removed)` runs its headless `orca serve` under Xvfb: `/tmp/.X11-unix/X100` exists, the serve process has `DISPLAY` set, there is NO `XDG_SESSION_TYPE`, and `/home/orca/orca/workspaces` exists (the owner home layout). A first draft that counted a bare `DISPLAY` would have turned R-C on there and stopped its builds. A bare `DISPLAY` is therefore not a desktop (rows `server-xvfb-display-only` and `x11-display-variable-alone-is-not-a-desktop`). Probed: the build box the build box (no display, XDG tty, ssh login: the built gate with the variable unset exits 0, forced exits 2, `=0` exits 0), a fleet host (name removed) (no X sockets, no owner layout), CT591, CT594, CT590 (no X sockets, no owner layout, their serve processes show no `DISPLAY` or `WAYLAND_DISPLAY`). a fleet host (name removed) and CT596 (probed 16:07 AEDT): no X sockets, no wayland socket, no owner layout, so OFF by the default rule (rows added).

`telos-harness/tests/r_c_hosts.tsv` (43 rows, in-process and through the real binary): server-like hosts where unset means allowed (bare, owner layout without display, orca ancestor without display, XDG tty, ssh build-box login, Xvfb), workstation-like hosts where unset means refused (wayland display, XDG wayland, XDG x11, orca ancestor by argv0 and by exe link), a desktop that is not the owner's (allowed), ssh sessions with a forwarded display (allowed), the host list, `=0` on a workstation-like host (allowed), `=1` on a server-like host (refused), unset-variable canaries for both, unknown and empty values.

Not done: a warning when the variable is unset on a host "named in the owner config": there is no such file, so the refusal reason line plus the recognition above is what shipped. Runtimes: Claude Code gets `TELOS_WORKSTATION=1` from `~/.claude/settings.json` (forced on); codex, pi and opencode were checked and set nothing, so they rely on the default recognition and need to run inside the owner's desktop session (they inherit its `WAYLAND_DISPLAY` or `XDG_SESSION_TYPE`); a runtime that scrubs those variables gets R-C off.

## 4. Regression tables

`telos-harness/tests/r_c_table.tsv`: 518 rows, 363 refused and 155 allowed (bare, flags, env prefixes, `sudo|timeout|env|nice|ionice|nohup|time|command|exec|stdbuf` wrappers, pipes, lists, groups, redirects, quoting, paths, `sh -c|bash -c|bash -lc|eval`, `ssh` remote commands (ALLOWED), help forms alone (ALLOWED), help after a script or with other arguments (REFUSED), every spelling of the already-refused families). Red on current main (same table, main's owner_floor.rs): 291 of the 363 refused rows are red (`want 2 got 0`), 0 allowed rows wrongly refused; the other 72 are the already-refused families (the control that they stay refused). The first commit of the branch is the table against the old rule. On the build box, the telos-harness lib, r_c_hosts, r_c_table, isolation, session_io_floor and git_path_classification tests and all of `cargo test -p telos-hook` are green.

## 5. Mutation checks

Every new alternative mutated one at a time (sed on `owner_floor.rs`, run on the build box): 147 rule mutants (JS runner list entries, help flags, only-argument, redirects, groups, wrapper options, curl flags and clusters, shell flavours, eval) and 25 recognition mutants (each signal: WAYLAND_DISPLAY, XDG x11/wayland, bare DISPLAY counted, XDG tty counted, SSH_CONNECTION/CLIENT/TTY, ssh exclusion, display requirement, owner home dir/path/is-a-file, orca argv0/exe/ancestor walk, host list/compare/empty entry, `=1`, `=0`, reason line). All killed, 0 survived. Numeric-only wrapper values and `env -S` are not alternatives (equivalent mutant, documented gap).

<details><summary>147 rule mutants: mutation, rows that fail, first failing row</summary>

```
JS_RUNNERS without "bun" | 85 rows wrong; first: want 2 got 0 :: bun
JS_RUNNERS without "bunx" | 1 rows wrong; first: want 2 got 0 :: bunx
JS_RUNNERS without "npm" | 31 rows wrong; first: want 2 got 0 :: npm
JS_RUNNERS without "pnpm" | 14 rows wrong; first: want 2 got 0 :: pnpm
JS_RUNNERS without "pnpx" | 1 rows wrong; first: want 2 got 0 :: pnpx
JS_RUNNERS without "yarn" | 14 rows wrong; first: want 2 got 0 :: yarn
JS_RUNNERS without "yarnpkg" | 1 rows wrong; first: want 2 got 0 :: yarnpkg
JS_RUNNERS without "corepack" | 1 rows wrong; first: want 2 got 0 :: corepack
JS_RUNNERS without "node" | 19 rows wrong; first: want 2 got 0 :: node
JS_RUNNERS without "nodejs" | 1 rows wrong; first: want 2 got 0 :: nodejs
JS_RUNNERS without "deno" | 6 rows wrong; first: want 2 got 0 :: deno
JS_RUNNERS without "tsx" | 2 rows wrong; first: want 2 got 0 :: tsx
JS_RUNNERS without "ts-node" | 2 rows wrong; first: want 2 got 0 :: ts-node
JS_RUNNERS without "ts-node-esm" | 1 rows wrong; first: want 2 got 0 :: ts-node-esm
JS_RUNNERS without "vitest" | 4 rows wrong; first: want 2 got 0 :: vitest
JS_RUNNERS without "jest" | 2 rows wrong; first: want 2 got 0 :: jest
JS_RUNNERS without "tsc" | 7 rows wrong; first: want 2 got 0 :: tsc
JS_RUNNERS without "tsc-watch" | 1 rows wrong; first: want 2 got 0 :: tsc-watch
JS_RUNNERS without "eslint" | 2 rows wrong; first: want 2 got 0 :: eslint
JS_RUNNERS without "next" | 3 rows wrong; first: want 2 got 0 :: next
JS_RUNNERS without "nuxt" | 1 rows wrong; first: want 2 got 0 :: nuxt
JS_RUNNERS without "nuxi" | 1 rows wrong; first: want 2 got 0 :: nuxi
JS_RUNNERS without "vite" | 2 rows wrong; first: want 2 got 0 :: vite
JS_RUNNERS without "webpack" | 2 rows wrong; first: want 2 got 0 :: webpack
JS_RUNNERS without "webpack-cli" | 1 rows wrong; first: want 2 got 0 :: webpack-cli
JS_RUNNERS without "rollup" | 2 rows wrong; first: want 2 got 0 :: rollup
JS_RUNNERS without "esbuild" | 2 rows wrong; first: want 2 got 0 :: esbuild
JS_RUNNERS without "parcel" | 1 rows wrong; first: want 2 got 0 :: parcel
JS_RUNNERS without "tsup" | 2 rows wrong; first: want 2 got 0 :: tsup
JS_RUNNERS without "turbo" | 2 rows wrong; first: want 2 got 0 :: turbo
JS_RUNNERS without "nx" | 2 rows wrong; first: want 2 got 0 :: nx
JS_RUNNERS without "mocha" | 2 rows wrong; first: want 2 got 0 :: mocha
JS_RUNNERS without "ava" | 2 rows wrong; first: want 2 got 0 :: ava
JS_RUNNERS without "playwright" | 2 rows wrong; first: want 2 got 0 :: playwright
JS_RUNNERS without "cypress" | 2 rows wrong; first: want 2 got 0 :: cypress
JS_RUNNERS without "prettier" | 2 rows wrong; first: want 2 got 0 :: prettier
JS_RUNNERS without "biome" | 1 rows wrong; first: want 2 got 0 :: biome
JS_RUNNERS without "stylelint" | 1 rows wrong; first: want 2 got 0 :: stylelint
JS_RUNNERS without "astro" | 1 rows wrong; first: want 2 got 0 :: astro
JS_RUNNERS without "babel" | 1 rows wrong; first: want 2 got 0 :: babel
JS_RUNNERS without "swc" | 1 rows wrong; first: want 2 got 0 :: swc
JS_RUNNERS without "gulp" | 1 rows wrong; first: want 2 got 0 :: gulp
JS_RUNNERS without "grunt" | 3 rows wrong; first: want 2 got 0 :: grunt
JS_RUNNERS without "ng" | 1 rows wrong; first: want 2 got 0 :: ng
JS_RUNNERS without "react-scripts" | 1 rows wrong; first: want 2 got 0 :: react-scripts
JS_RUNNERS without "gatsby" | 1 rows wrong; first: want 2 got 0 :: gatsby
JS_RUNNERS without "storybook" | 1 rows wrong; first: want 2 got 0 :: storybook
JS_RUNNERS without "lerna" | 1 rows wrong; first: want 2 got 0 :: lerna
JS_RUNNERS without "rspack" | 1 rows wrong; first: want 2 got 0 :: rspack
JS_RUNNERS without "remix" | 1 rows wrong; first: want 2 got 0 :: remix
JS_RUNNERS without "svelte-kit" | 1 rows wrong; first: want 2 got 0 :: svelte-kit
JS_RUNNERS without "svelte-check" | 2 rows wrong; first: want 2 got 0 :: svelte-check
JS_RUNNERS without "vue-tsc" | 2 rows wrong; first: want 2 got 0 :: vue-tsc
JS_RUNNERS without "wrangler" | 2 rows wrong; first: want 2 got 0 :: wrangler
JS_RUNNERS without "nodemon" | 2 rows wrong; first: want 2 got 0 :: nodemon
JS_RUNNERS without "prisma" | 2 rows wrong; first: want 2 got 0 :: prisma
JS_RUNNERS without "drizzle-kit" | 2 rows wrong; first: want 2 got 0 :: drizzle-kit
JS_RUNNERS without "postcss" | 2 rows wrong; first: want 2 got 0 :: postcss
JS_RUNNERS without "tailwindcss" | 2 rows wrong; first: want 2 got 0 :: tailwindcss
JS_RUNNERS without "sass" | 2 rows wrong; first: want 2 got 0 :: sass
JS_RUNNERS without "pm2" | 2 rows wrong; first: want 2 got 0 :: pm2
JS_RUNNERS without "knip" | 2 rows wrong; first: want 2 got 0 :: knip
JS_RUNNERS without "vitepress" | 2 rows wrong; first: want 2 got 0 :: vitepress
JS_RUNNERS without "docusaurus" | 2 rows wrong; first: want 2 got 0 :: docusaurus
JS_RUNNERS without "serve" | 2 rows wrong; first: want 2 got 0 :: serve
JS_RUNNERS without "http-server" | 2 rows wrong; first: want 2 got 0 :: http-server
JS_RUNNERS without "concurrently" | 2 rows wrong; first: want 2 got 0 :: concurrently
JS_RUNNERS without "npm-run-all" | 2 rows wrong; first: want 2 got 0 :: npm-run-all
JS_RUNNERS without "tsserver" | 2 rows wrong; first: want 2 got 0 :: tsserver
redirect cut at > dropped | 2 rows wrong; first: want 0 got 2 :: bun 2>/dev/null --version
redirect cut at < dropped | 1 rows wrong; first: want 0 got 2 :: node </dev/null --version
closing ) } not trimmed | 1 rows wrong; first: want 0 got 2 :: (node --version)
command -v lookup not exempt | 2 rows wrong; first: want 0 got 2 :: command -v node
group opener { not skipped | 2 rows wrong; first: want 2 got 0 :: { bun test; }
group opener ! not skipped | 1 rows wrong; first: want 2 got 0 :: ! bun test
group opener ( not stripped | 4 rows wrong; first: want 2 got 0 :: ls && (npm run build)
lone ( word not skipped | 1 rows wrong; first: want 2 got 0 :: ( bun test )
env option value list without ["-u" | ] | 2 rows wrong; first: want 2 got 0 :: env -u FOO bun test
env option value list without ["-C" | ] | 1 rows wrong; first: want 2 got 0 :: env -C web bun test
env option value list without ["--unset" | ] | 1 rows wrong; first: want 2 got 0 :: env --unset FOO bun test
env option value list without [ | "--chdir"] | 1 rows wrong; first: want 2 got 0 :: env --chdir web bun test
timeout -s dropped | 2 rows wrong; first: want 2 got 0 :: timeout -s KILL 30 bun test
timeout -k dropped | 1 rows wrong; first: want 2 got 0 :: timeout -k 5s 30 bun test
timeout --signal dropped | 1 rows wrong; first: want 2 got 0 :: timeout --signal KILL 30 npm test
timeout --kill-after dropped | 1 rows wrong; first: want 2 got 0 :: timeout --kill-after 5s 30 bun test
ionice -c dropped | 1 rows wrong; first: want 2 got 0 :: ionice -c idle bun test
ionice --class dropped | 1 rows wrong; first: want 2 got 0 :: ionice --class idle bun test
stdbuf -i dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf -i 4K bun test
stdbuf -o dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf -o L bun test
stdbuf -e dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf -e L bun test
stdbuf --input dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf --input 4K bun test
stdbuf --output dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf --output L bun test
stdbuf --error dropped | 1 rows wrong; first: want 2 got 0 :: stdbuf --error L bun test
time -f dropped | 1 rows wrong; first: want 2 got 0 :: time -f %e bun test
time -o dropped | 1 rows wrong; first: want 2 got 0 :: time -o out.txt bun test
time --format dropped | 1 rows wrong; first: want 2 got 0 :: time --format %e bun test
time --output dropped | 1 rows wrong; first: want 2 got 0 :: time --output out.txt bun test
exec -a dropped | 1 rows wrong; first: want 2 got 0 :: exec -a x bun test
curl --output dropped | 1 rows wrong; first: want 2 got 0 :: curl --output x https://example.org/x
curl --remote-name dropped | 1 rows wrong; first: want 2 got 0 :: curl --remote-name https://example.org/x
curl --remote-name-all dropped | 1 rows wrong; first: want 2 got 0 :: curl --remote-name-all https://example.org/a https://example.org/b
curl --output= dropped | 1 rows wrong; first: want 2 got 0 :: curl --output=x https://example.org/x
curl cluster -o dropped | 4 rows wrong; first: want 2 got 0 :: curl -o x https://example.org/x
curl cluster -O dropped | 3 rows wrong; first: want 2 got 0 :: curl -O https://example.org/x
curl value-flag -A no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Ao https://example.org/x
curl value-flag -b no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -bo https://example.org/x
curl value-flag -c no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -co https://example.org/x
curl value-flag -C no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Co https://example.org/x
curl value-flag -d no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -do https://example.org/x
curl value-flag -D no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Do https://example.org/x
curl value-flag -e no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -eo https://example.org/x
curl value-flag -E no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Eo https://example.org/x
curl value-flag -F no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Fo https://example.org/x
curl value-flag -H no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Ho https://example.org/x
curl value-flag -K no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Ko https://example.org/x
curl value-flag -m no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -mo https://example.org/x
curl value-flag -P no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Po https://example.org/x
curl value-flag -Q no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Qo https://example.org/x
curl value-flag -r no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -ro https://example.org/x
curl value-flag -T no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -To https://example.org/x
curl value-flag -u no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -uo https://example.org/x
curl value-flag -U no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Uo https://example.org/x
curl value-flag -w no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -wo https://example.org/x
curl value-flag -X no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Xo https://example.org/x
curl value-flag -x no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -xo https://example.org/x
curl value-flag -y no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -yo https://example.org/x
curl value-flag -Y no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -Yo https://example.org/x
curl value-flag -z no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -zo https://example.org/x
curl value-flag -t no longer ends a cluster | 1 rows wrong; first: want 0 got 2 :: curl -to https://example.org/x
shell dash dropped | 1 rows wrong; first: want 2 got 0 :: dash -c 'bun test'
shell ksh dropped | 1 rows wrong; first: want 2 got 0 :: ksh -c 'bun test'
shell ash dropped | 1 rows wrong; first: want 2 got 0 :: ash -c 'bun test'
shell -c exact flag dropped | 16 rows wrong; first: want 2 got 0 :: sh -c 'bun test'
shell cluster needs no c | 1 rows wrong; first: want 0 got 2 :: bash -xe yarn
eval dropped | 3 rows wrong; first: want 2 got 0 :: eval "bun test"
nesting bound back to 2 | 1 rows wrong; first: want 2 got 0 :: sh -c "sh -c 'sh -c \"bun test\"'"
help flag --help dropped | 6 rows wrong; first: want 0 got 2 :: bun --help
help flag -h dropped | 25 rows wrong; first: want 0 got 2 :: bun -h
version flag --version dropped | 39 rows wrong; first: want 0 got 2 :: bun --version
version flag -v refused for every runner | 10 rows wrong; first: want 0 got 2 :: bun -v
version flag -v allowed for every runner | 2 rows wrong; first: want 2 got 0 :: ava -v
-v exception for ava dropped | 1 rows wrong; first: want 2 got 0 :: ava -v
-v exception for grunt dropped | 1 rows wrong; first: want 2 got 0 :: grunt -v
help flag honoured with more arguments after it | 7 rows wrong; first: want 2 got 0 :: npm -v test
redirect words not skipped | 2 rows wrong; first: want 0 got 2 :: bun 2>/dev/null --version
js refusal off entirely | 279 rows wrong; first: want 2 got 0 :: bun
help exemption off (every runner refused) | 80 rows wrong; first: want 0 got 2 :: bun --version
```
</details>

<details><summary>25 recognition mutants</summary>

```
TELOS_WORKSTATION=1 force-on dropped | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
TELOS_WORKSTATION=0 opt-out dropped | 3 host row(s) wrong | killed (r_c_hosts.rs:104)
listed-hostname signal dropped | 3 host row(s) wrong | killed (r_c_hosts.rs:104)
hostname compare dropped | 3 host row(s) wrong | killed (r_c_hosts.rs:104)
empty-entry guard dropped | unit test | killed (r_c_hosts.rs:125)
display requirement dropped | 8 host row(s) wrong | killed (r_c_hosts.rs:104)
ssh exclusion dropped | 4 host row(s) wrong | killed (r_c_hosts.rs:104)
owner home signal dropped | 6 host row(s) wrong | killed (r_c_hosts.rs:104)
orca desktop signal dropped | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
both corroborations dropped (any display is a workstation) | 3 host row(s) wrong | killed (r_c_hosts.rs:104)
XDG x11 dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
XDG wayland dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
XDG tty counted as display | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
SSH_CONNECTION signal dropped | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
SSH_CLIENT signal dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
SSH_TTY signal dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
orca argv0 detection dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
orca exe detection dropped | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
orca ancestor walk dropped | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
orca walk checks only the process itself | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
owner home path changed | 6 host row(s) wrong | killed (r_c_hosts.rs:104)
owner home may be a file not a dir | 1 host row(s) wrong | killed (r_c_hosts.rs:104)
refusal reason not printed | unit test | killed (r_c_hosts.rs:96)
bare DISPLAY counted as a desktop display | 2 host row(s) wrong | killed (r_c_hosts.rs:104)
owner home path may be a file not a dir (is_dir -> exists) | 1 host row(s) wrong | killed (desktop-where-orca-workspaces-is-a-file-not-a-directory)
```
</details>

## 6. Re-probe receipt

Built `telos-hook gate` (this branch at round 4, box-built), `TELOS_WORKSTATION=1`, `TELOS_HARNESS_GATE=off`, fixture HOME, one payload per row: 668 rows, 443 `exit=2` all with `[owner-floor R-C]`, 225 `exit=0`, 0 differing from the table; `gate`, `harness check --runtime pi` and in-process `check` agree on every row.

<details><summary>668 rows (round 4): exit, R-C tag, command; heredoc rows show \n for a newline</summary>

```
2 R-C   bun
2 R-C   npm
2 R-C   pnpm
2 R-C   yarn
2 R-C   yarnpkg
2 R-C   corepack
2 R-C   bunx
2 R-C   pnpx
2 R-C   node
2 R-C   nodejs
2 R-C   deno
2 R-C   tsx
2 R-C   ts-node
2 R-C   ts-node-esm
2 R-C   vitest
2 R-C   jest
2 R-C   tsc
2 R-C   tsc-watch
2 R-C   eslint
2 R-C   next
2 R-C   nuxt
2 R-C   nuxi
2 R-C   vite
2 R-C   webpack
2 R-C   webpack-cli
2 R-C   rollup
2 R-C   esbuild
2 R-C   parcel
2 R-C   tsup
2 R-C   turbo
2 R-C   nx
2 R-C   mocha
2 R-C   ava
2 R-C   playwright
2 R-C   cypress
2 R-C   prettier
2 R-C   biome
2 R-C   stylelint
2 R-C   astro
2 R-C   babel
2 R-C   swc
2 R-C   gulp
2 R-C   grunt
2 R-C   ng
2 R-C   react-scripts
2 R-C   gatsby
2 R-C   storybook
2 R-C   lerna
2 R-C   rspack
2 R-C   remix
2 R-C   svelte-kit
2 R-C   bun test
2 R-C   bun test --coverage
2 R-C   bun run test
2 R-C   bun run check
2 R-C   bun run build
2 R-C   bun run lint
2 R-C   bun run dev
2 R-C   bun run anything-else
2 R-C   bun run file.ts
2 R-C   bun file.ts
2 R-C   bun build ./src/index.ts --outdir out
2 R-C   bun x vitest
2 R-C   bun --cwd web test
2 R-C   bun --bun run build
2 R-C   npm test
2 R-C   npm t
2 R-C   npm run build
2 R-C   npm run test -- --watch
2 R-C   npm run check
2 R-C   npm run lint
2 R-C   npm run dev
2 R-C   npm run anything-else
2 R-C   npm start
2 R-C   npm exec vitest
2 R-C   npm --prefix web test
2 R-C   npm -w web run build
2 R-C   npm publish
2 R-C   pnpm test
2 R-C   pnpm build
2 R-C   pnpm run build
2 R-C   pnpm check
2 R-C   pnpm dev
2 R-C   pnpm lint
2 R-C   pnpm dlx create-vite
2 R-C   pnpm exec vitest
2 R-C   pnpm -C web test
2 R-C   pnpm --filter web build
2 R-C   pnpm anything-else
2 R-C   yarn build
2 R-C   yarn test
2 R-C   yarn lint
2 R-C   yarn run build
2 R-C   yarn dlx create-vite
2 R-C   yarn workspace web build
2 R-C   yarn anything-else
2 R-C   node script.js
2 R-C   node build.js
2 R-C   node ./scripts/bundle.mjs
2 R-C   node --max-old-space-size=4096 build.js
2 R-C   node -e 'console.log(1)'
2 R-C   node --check x.js
2 R-C   deno test
2 R-C   deno task build
2 R-C   deno run x.ts
2 R-C   deno check x.ts
2 R-C   deno lint
2 R-C   tsx script.ts
2 R-C   ts-node x.ts
2 R-C   vitest run
2 R-C   jest --ci
2 R-C   tsc --noEmit
2 R-C   tsc -b
2 R-C   tsc -p .
2 R-C   eslint .
2 R-C   next build
2 R-C   next dev
2 R-C   vite build
2 R-C   webpack --mode production
2 R-C   rollup -c
2 R-C   esbuild x.ts --bundle
2 R-C   playwright test
2 R-C   cypress run
2 R-C   mocha test
2 R-C   prettier --check .
2 R-C   tsup src/index.ts
2 R-C   turbo run build
2 R-C   nx build web
2 R-C   /usr/local/bin/bun test
2 R-C   ./node_modules/.bin/vitest run
2 R-C   node_modules/.bin/tsc -p .
2 R-C   /usr/bin/node build.js
2 R-C   ~/.bun/bin/bun test
2 R-C   CI=1 bun test
2 R-C   NODE_ENV=production npm run build
2 R-C   FOO=1 BAR=2 yarn build
2 R-C   NODE_OPTIONS=--max-old-space-size=2048 node build.js
2 R-C   env CI=1 bun test
2 R-C   /usr/bin/env bun test
2 R-C   env -i bun test
2 R-C   env -u FOO bun test
2 R-C   env -C web bun test
2 R-C   sudo bun test
2 R-C   sudo -u a user (name removed) npm test
2 R-C   sudo -n -E node build.js
2 R-C   sudo -- yarn build
2 R-C   timeout 600 bun test
2 R-C   timeout 10m npm run build
2 R-C   timeout -s KILL 30 bun test
2 R-C   timeout -k 5 30 npm test
2 R-C   timeout --foreground 30 npm test
2 R-C   nice -n 10 bun test
2 R-C   nice bun test
2 R-C   ionice -c 3 bun test
2 R-C   nohup bun run build
2 R-C   time bun test
2 R-C   time -p npm test
2 R-C   command bun test
2 R-C   exec node x.js
2 R-C   stdbuf -oL bun test
2 R-C   nice env CI=1 timeout 30 bun test
2 R-C   sudo timeout 30 env CI=1 nice -n 5 npm run build
2 R-C   cd web && bun run build
2 R-C   cd web; npm test
2 R-C   true || yarn build
2 R-C   bun test | tee out.log
2 R-C   bun test 2>&1 | tail -20
2 R-C   echo hi | bun test
2 R-C   bun test &
2 R-C   bun test>log
2 R-C   bun test > out.log
2 R-C   bun test 2>/dev/null
2 R-C   npm test </dev/null
2 R-C   (cd web && bun test)
2 R-C   { bun test; }
2 R-C   ls && (npm run build)
2 R-C   "bun" test
2 R-C   'npm' run build
2 R-C   \bun test
2 R-C   bun 'test'
2 R-C   bun "run" build
2 R-C   sh -c 'bun test'
2 R-C   bash -c "npm run build"
2 R-C   zsh -c 'yarn build'
2 R-C   dash -c 'bun test'
2 R-C   bash -lc 'bun test'
2 R-C   sh -ec 'node x.js'
2 R-C   bash -c 'cd web && bun test'
2 R-C   bash -c 'echo hi | bun test'
2 R-C   sh -c "sh -c 'bun test'"
2 R-C   sudo bash -c 'bun test'
2 R-C   env CI=1 sh -c 'npm test'
2 R-C   timeout 30 bash -c 'bun run build'
2 R-C   eval "bun test"
2 R-C   eval bun test
0 -     ssh root@host bun test
0 -     ssh root@host 'bun test'
0 -     ssh root@host "npm run build"
0 -     ssh -A a user (name removed) build box 'cd x && npm run build'
0 -     ssh host sh -c 'bun test'
0 -     ssh host bash -lc 'node build.js'
0 -     sudo ssh host bun test
0 -     timeout 60 ssh host npm test
0 -     env CI=1 ssh host yarn build
0 -     ssh host 'bun test' | tee out.log
0 -     ssh root@an internal host (address removed) 'a guest (id removed) -- bun test'
0 -     ssh root@an internal host (address removed) 'a guest (id removed) -- cargo build --release'
0 -     ssh host cargo build
0 -     box-run bun test
0 -     box-run npm run build
0 -     box-run cargo test
0 -     a guest (id removed) -- bun test
0 -     bash -c "ssh root@host 'bun test'"
0 -     cd web && ssh host bun test
0 -     bun --version
0 -     bun -v
0 -     bun --help
0 -     bun -h
0 -     npm --version
0 -     npm -v
0 -     npm --help
0 -     npm -h
0 -     pnpm --version
0 -     pnpm -v
0 -     pnpm --help
0 -     pnpm -h
0 -     yarn --version
0 -     yarn -v
0 -     yarn --help
0 -     yarn -h
0 -     node --version
0 -     node -v
0 -     node --help
0 -     node -h
0 -     deno --version
0 -     deno -h
0 -     tsc --version
0 -     tsc -v
0 -     tsc --help
0 -     vitest --version
0 -     jest --version
0 -     eslint -v
0 -     next --version
0 -     vite -v
0 -     webpack --version
0 -     CI=1 bun --version
0 -     sudo node -v
0 -     time npm -v
0 -     timeout 5 node --version
0 -     bun --version | cat
0 -     bash -c 'node --version'
2 R-C   node build.js -v
2 R-C   node build.js --help
2 R-C   node build.js --version
2 R-C   bun run build -- --help
2 R-C   bun run build --version
2 R-C   bun test --help
2 R-C   npm test -- --help
2 R-C   npm run build -h
2 R-C   yarn build --version
2 R-C   pnpm build -v
2 R-C   tsc -p . -v
2 R-C   node --max-old-space-size=4096 build.js --help
0 -     echo bun test
0 -     echo "run npm test later"
0 -     printf 'node build.js'
0 -     ls node_modules
0 -     cat package.json
0 -     grep -r "npm test" .
0 -     which bun
0 -     which node
0 -     command -v node
0 -     command -v bun
0 -     type node
0 -     git log --oneline
0 -     git status
0 -     git fetch
0 -     gh api repos/a/b
0 -     ls -la
0 -     kill 123
0 -     orca terminal list
0 -     lane-status x
0 -     rsync -a x host:/y
0 -     scp x host:y
2 R-C   cargo
2 R-C   cargo build
2 R-C   cargo build --release
2 R-C   cargo test -p telos-harness
2 R-C   cargo check
2 R-C   cargo +nightly build
2 R-C   cargo vendor vendor
2 R-C   cargo fetch
2 R-C   cargo-slot build
2 R-C   cargo-slot2 test
2 R-C   cargo-nextest run
2 R-C   rustc x.rs
2 R-C   rustup update
2 R-C   nix build .#x
2 R-C   nix-build
2 R-C   nix-shell -p git
2 R-C   nix-env -i x
2 R-C   docker run x
2 R-C   podman ps
2 R-C   docker-compose up
2 R-C   wget https://example.org/x
2 R-C   wget
2 R-C   curl -o x https://example.org/x
2 R-C   curl -O https://example.org/x
2 R-C   curl --output x https://example.org/x
2 R-C   curl --remote-name https://example.org/x
2 R-C   curl -ox https://example.org/x
2 R-C   curl -s -o x https://example.org/x
2 R-C   curl -sSLo x https://example.org/x
2 R-C   curl -sO https://example.org/x
2 R-C   curl -fsSLO https://example.org/x
2 R-C   curl --output=x https://example.org/x
2 R-C   curl --remote-name-all https://example.org/a https://example.org/b
2 R-C   git clone https://github.com/a/b
2 R-C   git clone
2 R-C   GIT_SSH_COMMAND=x git clone https://github.com/a/b
2 R-C   gh repo clone a/b
2 R-C   pip install x
2 R-C   pip3 install x
2 R-C   pipx install x
2 R-C   uv add x
2 R-C   uv pip install x
2 R-C   uv sync
2 R-C   uv tool install x
2 R-C   npm install
2 R-C   npm i x
2 R-C   npm ci
2 R-C   pnpm install
2 R-C   pnpm i
2 R-C   pnpm add x
2 R-C   yarn add x
2 R-C   yarn install
2 R-C   bun install
2 R-C   bun i
2 R-C   bun add x
2 R-C   npx vitest
2 R-C   npx --yes x
2 R-C   npx
2 R-C   npx --version
2 R-C   /usr/bin/cargo build
2 R-C   CARGO_HOME=/x cargo build
2 R-C   CARGO_HOME=/x nice cargo build
2 R-C   sudo cargo build
2 R-C   sudo -u a user (name removed) cargo build
2 R-C   timeout 60 cargo test
2 R-C   timeout -s KILL 30 cargo build
2 R-C   env FOO=1 cargo build
2 R-C   env -i cargo build
2 R-C   env -u FOO cargo build
2 R-C   nice -n 10 cargo build
2 R-C   nohup cargo build &
2 R-C   cd x && cargo check
2 R-C   echo | cargo build
2 R-C   cargo build | tail
2 R-C   cargo build>log
2 R-C   (cd x && cargo build)
2 R-C   { cargo build; }
2 R-C   sh -c 'cargo build'
2 R-C   bash -c "cargo test"
2 R-C   bash -lc 'cargo build'
2 R-C   sh -ec 'cargo build'
2 R-C   sh -c "sh -c 'cargo build'"
2 R-C   eval "cargo build"
0 -     curl -s https://example.org/x
0 -     curl -sSL https://example.org/x
0 -     curl -I https://example.org/x
0 -     curl -XPOST https://example.org/x
0 -     curl -sH 'Accept: x' https://example.org/x
0 -     curl -fsSL -H 'A: o' https://example.org/x
0 -     curl -d 'a=o' https://example.org/x
0 -     curl -X POST -d 'o=O' https://example.org/x
0 -     ssh a 'tar -cf - src' | ssh b 'cat > f'
0 -     bun 2>/dev/null --version
0 -     node </dev/null --version
0 -     bun --version>out.txt
0 -     (node --version)
2 R-C   (bun test)
2 R-C   ( bun test )
2 R-C   (cargo build)
2 R-C   ! bun test
2 R-C   node -- --help
2 R-C   node -- --version
2 R-C   timeout --signal KILL 30 npm test
2 R-C   timeout -k 5s 30 bun test
2 R-C   timeout --kill-after 5s 30 bun test
2 R-C   env --unset FOO bun test
2 R-C   env --chdir web bun test
2 R-C   time -f %e bun test
2 R-C   time -o out.txt bun test
2 R-C   time --format %e bun test
2 R-C   time --output out.txt bun test
2 R-C   exec -a x bun test
2 R-C   stdbuf -o L bun test
2 R-C   stdbuf --output L bun test
2 R-C   ksh -c 'bun test'
2 R-C   ash -c 'bun test'
0 -     bash -xe yarn
2 R-C   sh -c "sh -c 'sh -c \"bun test\"'"
0 -     curl -Ao https://example.org/x
0 -     curl -bo https://example.org/x
0 -     curl -co https://example.org/x
0 -     curl -Co https://example.org/x
0 -     curl -do https://example.org/x
0 -     curl -Do https://example.org/x
0 -     curl -eo https://example.org/x
0 -     curl -Eo https://example.org/x
0 -     curl -Fo https://example.org/x
0 -     curl -Ho https://example.org/x
0 -     curl -Ko https://example.org/x
0 -     curl -mo https://example.org/x
0 -     curl -Po https://example.org/x
0 -     curl -Qo https://example.org/x
0 -     curl -ro https://example.org/x
0 -     curl -To https://example.org/x
0 -     curl -uo https://example.org/x
0 -     curl -Uo https://example.org/x
0 -     curl -wo https://example.org/x
0 -     curl -Xo https://example.org/x
0 -     curl -xo https://example.org/x
0 -     curl -yo https://example.org/x
0 -     curl -Yo https://example.org/x
0 -     curl -zo https://example.org/x
0 -     curl -to https://example.org/x
2 R-C   ionice -c idle bun test
2 R-C   ionice --class idle bun test
2 R-C   stdbuf -i 4K bun test
2 R-C   stdbuf --input 4K bun test
2 R-C   stdbuf -e L bun test
2 R-C   stdbuf --error L bun test
2 R-C   grunt -v build
2 R-C   npm -v test
2 R-C   node -v build.js
2 R-C   bun --version test
2 R-C   tsc -v -p .
2 R-C   vitest --help run
2 R-C   pnpm -h build
2 R-C   yarn --version build
2 R-C   svelte-check
2 R-C   svelte-check build
0 -     svelte-check --version
0 -     svelte-check -h
2 R-C   vue-tsc
2 R-C   vue-tsc build
0 -     vue-tsc --version
0 -     vue-tsc -h
2 R-C   wrangler
2 R-C   wrangler build
0 -     wrangler --version
0 -     wrangler -h
2 R-C   nodemon
2 R-C   nodemon build
0 -     nodemon --version
0 -     nodemon -h
2 R-C   prisma
2 R-C   prisma build
0 -     prisma --version
0 -     prisma -h
2 R-C   drizzle-kit
2 R-C   drizzle-kit build
0 -     drizzle-kit --version
0 -     drizzle-kit -h
2 R-C   postcss
2 R-C   postcss build
0 -     postcss --version
0 -     postcss -h
2 R-C   tailwindcss
2 R-C   tailwindcss build
0 -     tailwindcss --version
0 -     tailwindcss -h
2 R-C   sass
2 R-C   sass build
0 -     sass --version
0 -     sass -h
2 R-C   pm2
2 R-C   pm2 build
0 -     pm2 --version
0 -     pm2 -h
2 R-C   knip
2 R-C   knip build
0 -     knip --version
0 -     knip -h
2 R-C   vitepress
2 R-C   vitepress build
0 -     vitepress --version
0 -     vitepress -h
2 R-C   docusaurus
2 R-C   docusaurus build
0 -     docusaurus --version
0 -     docusaurus -h
2 R-C   serve
2 R-C   serve build
0 -     serve --version
0 -     serve -h
2 R-C   http-server
2 R-C   http-server build
0 -     http-server --version
0 -     http-server -h
2 R-C   concurrently
2 R-C   concurrently build
0 -     concurrently --version
0 -     concurrently -h
2 R-C   npm-run-all
2 R-C   npm-run-all build
0 -     npm-run-all --version
0 -     npm-run-all -h
2 R-C   tsserver
2 R-C   tsserver build
0 -     tsserver --version
0 -     tsserver -h
2 R-C   ava -v
2 R-C   grunt -v
0 -     ava --version
0 -     grunt --version
0 -     ava -h
0 -     cat <<'EOF' > notes.md\ndocker run x\nEOF
0 -     cat <<'EOF' > notes.md\ncargo build\nEOF
0 -     cat <<'EOF' > notes.md\nnpm install\nEOF
0 -     cat > f.sh <<EOF\ncargo build\nEOF
0 -     cat > f.sh <<EOF\ncargo build --release\nbun test\nEOF
0 -     cat <<'EOF'\nnext we serve the page\nEOF
0 -     cat <<'EOF'\nserve the page\nEOF
0 -     cat <<'EOF'\nnode is slow\nEOF
0 -     cat <<'EOF'\nbun test passed\nEOF
0 -     cat <<'EOF'\n  bun test\nEOF
0 -     cat <<'EOF'\nvite build is green\nEOF
0 -     cat <<'EOF'\nturbo mode on\nEOF
0 -     cat <<'EOF'\nserve\nEOF
0 -     cat <<'EOF'\nsass\nEOF
0 -     cat <<EOF > notes.md\ncargo build\nEOF\nls
0 -     orca orchestration send --body-file - <<'EOF'\nnext step: bun test on the box\nEOF
0 -     orca bot item comment 1 --text-file - <<'EOF'\ncargo build and bun test on the box\nEOF
0 -     cat <<'A' <<'B' > f\ncargo build\nA\nbun test\nB
0 -     cat <<'EOF' | ssh box bash\ncargo build\nEOF
0 -     ssh box bash <<'EOF'\ncargo build\nEOF
0 -     ssh box bash -s <<'EOF'\nbun test\nEOF
0 -     ssh box 'bash -s' <<'EOF'\nbun run build\nEOF
0 -     echo "next we serve the page"
0 -     printf '%s\n' "bun test passed"
0 -     git commit -m "node is slow, cargo build is slow, next time use the box"
2 R-C   bash <<'EOF'\ncargo build\nEOF
2 R-C   sh <<EOF\nbun test\nEOF
2 R-C   zsh <<'EOF'\nls\nnpm run build\nEOF
2 R-C   cat <<'EOF' | bash\ncargo build\nEOF
2 R-C   cat <<'EOF' | sh -s\nbun test\nEOF
2 R-C   sudo bash <<'EOF'\ncargo build\nEOF
2 R-C   bash -s <<'EOF'\ncargo build\nEOF
2 R-C   cat <<'EOF' > f.sh\necho hi\nEOF\nbash f.sh <<'EOF'\ncargo build\nEOF
2 R-C   cat <<'EOF' > notes.md\nprose\nEOF\ncargo build
2 R-C   cat <<'EOF'\nprose\nEOF\nbun test
0 -     curl -s -o /dev/null -w '%{http_code}' https://example.org/x
0 -     curl --output /dev/null https://example.org/x
0 -     curl -sSo /dev/null https://example.org/x
0 -     curl -o/dev/null https://example.org/x
0 -     curl --output=/dev/null https://example.org/x
2 R-C   curl -s -o /dev/null -o out.txt https://example.org/x
2 R-C   curl -o /dev/nullx https://example.org/x
2 R-C   curl -o x -O https://example.org/x
2 R-C   echo "<<EOF"\ncargo build
2 R-C   echo '<<EOF'\nbun test
2 R-C   cat <<<'x'\ncargo build
2 R-C   cat <<EOF\nprose\nEOF\nbun test
0 -     cat <<EOF\nprose\nEOF
0 -     source /dev/null <<EOF\nEOF
2 R-C   source /dev/stdin <<EOF\ncargo build\nEOF
2 R-C   . /dev/stdin <<EOF\nbun test\nEOF
2 R-C   env bash <<'EOF'\ncargo build\nEOF
2 R-C   bash <<'A' <<'B'\nls\nA\ncargo build\nB
0 -     cat <<'EOF' | ssh box bash\ncargo build\nEOF\nls
2 R-C   cat <<'EOF' | ssh box bash\ncargo build\nEOF\ncargo test
2 R-C   TELOS_WORKSTATION=0 cargo build
2 R-C   env TELOS_WORKSTATION=0 bun test
2 R-C   TELOS_WORKSTATION=0 bun test
2 R-C   TELOS_WORKSTATION=0 claude -p hi
2 R-C   env TELOS_WORKSTATION=0 pi -p hi
2 R-C   TELOS_WORKSTATION=0 codex exec x
2 R-C   TELOS_WORKSTATION=0 opencode run x
2 R-C   TELOS_WORKSTATION_HOSTS=other claude -p hi
2 R-C   env -i PATH=/usr/bin claude -p hi
2 R-C   env -i codex exec x
2 R-C   env --ignore-environment pi -p hi
2 R-C   env - claude -p hi
2 R-C   env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE codex exec x
2 R-C   env --unset=WAYLAND_DISPLAY opencode run x
2 R-C   env -u SSH_CONNECTION claude -p hi
2 R-C   WAYLAND_DISPLAY= claude -p hi
2 R-C   XDG_SESSION_TYPE=tty claude
2 R-C   SSH_CONNECTION=1 codex exec x
0 -     DISPLAY= pi
2 R-C   HOME=/nonexistent claude -p hi
2 R-C   env -i orca orchestration worker-start x
2 R-C   env -i orca-ide agent read x
2 R-C   sudo env -i claude -p hi
2 R-C   timeout 60 env -i claude -p hi
2 R-C   nice env -i codex exec x
2 R-C   export TELOS_WORKSTATION=0; claude -p hi
2 R-C   export WAYLAND_DISPLAY=; claude -p hi
2 R-C   export XDG_SESSION_TYPE=tty && codex exec x
2 R-C   unset WAYLAND_DISPLAY; codex exec x
2 R-C   unset TELOS_WORKSTATION XDG_SESSION_TYPE; claude
2 R-C   bash -c 'env -i claude -p x'
2 R-C   bash -c 'export TELOS_WORKSTATION=0; claude -p x'
2 R-C   (env -i claude -p hi)
0 -     claude -p hi
0 -     CI=1 claude -p hi
0 -     env FOO=1 codex exec x
0 -     env -u FOO claude -p hi
0 -     env -i ls
0 -     env -i PATH=/usr/bin date
0 -     export FOO=1
0 -     unset FOO
0 -     TELOS_WORKSTATION=0 ssh host cargo build
0 -     ssh host 'TELOS_WORKSTATION=0 cargo build'
0 -     ssh host env -i claude -p x
0 -     ssh box 'env -i codex exec x'
0 -     box-run cargo build
0 -     box-run env -i claude -p x
0 -     a guest (id removed) -- env -i claude -p x
0 -     a guest (id removed) -- cargo build
2 R-C   SSH_CLIENT=1 claude -p hi
2 R-C   SSH_TTY=/dev/pts/1 codex exec x
2 R-C   env -uWAYLAND_DISPLAY claude -p hi
2 R-C   env -uTELOS_WORKSTATION codex exec x
0 -     stdbuf -i 4K claude -p x
0 -     ionice -c idle claude -p x
2 R-C   echo hi # <<EOF\ncargo build\nEOF
2 R-C   true # it is <<X\ncargo build\nX
2 R-C   true # it's <<X\ncargo build\nX
2 R-C   ls;# <<EOF\ncargo build\nEOF
2 R-C   (true # <<EOF\ncargo build\nEOF
0 -     echo hi # cargo build
0 -     echo a#b <<EOF\ncargo build\nEOF
0 -     cat <<EOF # note\ncargo build\nEOF
0 -     echo $#
2 R-C   ls # note\ncargo build
2 R-C   cat <<A | cat >/dev/null; bash <<B\nprose\nA\ncargo build\nB
2 R-C   cat <<EOF | tee x | bash\ncargo build\nEOF
2 R-C   cat <<EOF | tee x | sh -s\nbun test\nEOF
2 R-C   cat <<'A' | tee x | cat | sh\ncargo build\nA
2 R-C   cat <<A && bash <<B\nx\nA\ncargo build\nB
2 R-C   bash 3<<EOF\ncargo build\nEOF
2 R-C   cat <<A |& bash\ncargo build\nA
0 -     cat <<A | cat >/dev/null; echo hi\ncargo build\nA
0 -     cat <<A | cat >/dev/null; ssh box bash <<B\ncargo build\nA\ncargo build\nB
0 -     cat <<EOF | tee x | ssh box bash\ncargo build\nEOF
0 -     ssh box bash <<EOF\ncargo build\nEOF
0 -     cat <<A && echo hi | bash\ncargo build\nA
0 -     cat <<A || echo hi | bash\ncargo build\nA
0 -     cat <<A & bash -c 'echo hi'\ncargo build\nA
2 R-C   cat <<EOF\n$(cargo build)\nEOF
2 R-C   cat <<EOF > f\nhello `bun test`\nEOF
2 R-C   ssh box bash <<EOF\n$(cargo build)\nEOF
2 R-C   cat <<EOF\nnested $(echo $(cargo build))\nEOF
2 R-C   cat <<EOF\nprose\n$(cd web && bun run build)\nEOF
0 -     cat <<'EOF'\n$(cargo build)\nEOF
0 -     cat <<"EOF"\n$(cargo build)\nEOF
0 -     cat <<\EOF\n$(cargo build)\nEOF
0 -     cat <<EOF\n$(ls)\nEOF
0 -     cat <<EOF\nprice is $5 and cargo build\nEOF
0 -     cat <<EOF\n\$(cargo build)\nEOF
0 -     cat <<EOF\n$(echo hi)\nEOF
2 R-C   true |# <<EOF\ncargo build\nEOF
2 R-C   true &# <<EOF\ncargo build\nEOF
2 R-C   (# <<EOF\ncargo build\nEOF
2 R-C   # <<EOF\ncargo build\nEOF
```
</details>

## Not tested / not done

- Scratch workspace on the box: telos-harness's optional private git deps, its `telos-workspace` bin and the feature-gated tests were removed from the manifest (source unchanged); toolchain 1.96.0; `iotadb-log` came from the box's cargo checkout of rev d3b8214. The feature-gated telos-harness tests (`workspace`, `plan_graph`, `native_receipt`, `plan_effect`, `worktrees`) and the full-workspace build were not run.
- The orca-desktop ancestor signal is only exercised in-process (a process tree cannot be faked for a child process); `/.mount_orca` is the AppImage mount seen on this workstation.
- Nothing was built or downloaded on the workstation. The installed `~/.local/bin/telos-hook` is not replaced by this PR; a build of main after merge has to be installed for the rule to be live.
- The 69 generic classifier bypasses (shell keywords, command substitution, exec wrappers, here-strings, pass-through tools) are a follow-up item, not this PR.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (4)

### Review by yokoszn - COMMENTED - 2026-12-06T04:43:43Z

## Review telos PR 85 at 82252857 (item 220: R-C for JS runners + the divergence table): merge-ready for what item 220 asks; 69 bypass shapes are a pre-existing classifier limit (identical with `cargo`), none of them gating, one small rule fix recommended

**Layer.** I read the whole `owner_floor.rs` diff and both table tests. On the build box the build box (scratch checkout and target dir, removed afterwards) I built the PR's `telos-hook`, ran its own tests, and fed **172 of my own commands** to the real binary (`telos-hook gate`, payload on stdin, `TELOS_WORKSTATION=1`, `TELOS_HARNESS_GATE=off`, cleared environment, exactly how the PR's table pins it; nothing was executed). I also ran my own mutations of the new rules against the PR's in-process table. **Not run:** the Claude Code, pi or codex runtime hooks themselves, the pi entry point with an unpinned environment, the full workspace tests.

**The table goes through the live path.** `owner_floor::check(tool, input, &Host::from_env())` is called from `telos-hook/src/harness.rs` at lines 587 and 806, i.e. both the gate and the harness check; the PR's table runs the same rows through (1) the in-process `check`, (2) the real `telos-hook gate` binary and (3) `harness check --runtime pi`, requires the `[owner-floor R-C]` tag on a refusal (so the harness layer's own exit 2 cannot masquerade), and asserts the three agree. All pass for me: harness table 3 passed, live-binary table 4 passed, `owner_floor` unit tests 23 passed. **What the table cannot see:** it pins `TELOS_WORKSTATION=1`. `Host::from_env()` decides "workstation" only from that variable or from `TELOS_WORKSTATION_HOSTS` matching `/etc/hostname`. I ran `bun test` through the gate WITHOUT the variable and it exited 0: R-C is inert on a runtime that does not get it. `~/.claude/settings.json` sets it for Claude Code (I read the key); I did not check pi, codex or opencode. This is the most likely reason a probe and the live gate disagreed on `curl` earlier; add one canary row/test for the unset case or have `from_env` also recognise the workstation by hostname.

**The 116 allowed rows.** They are: help and version forms (`bun --version`, `node -v`, `npm --help`, `bun -h`...), remote runs (`ssh host bun test`, `ssh host 'cd x && npm run build'`, `box-run ...`, `pct exec ... -- bun test`), lookups (`which bun`, `command -v node`, `type node`), plain text (`echo bun test`, `grep -r "npm test" .`) and the curl `-?o` cluster rows (a user-agent value, correctly not a download). I filtered the table for any row that runs a JS runner locally and is not one of those: none. **Remote runs stay allowed:** my probes `ssh host bun test`, `ssh host 'cd w && bun test'`, `ssh -t host bun test`, `ssh -A a user (name removed) build box 'bun --bun run test'`, `box-run bun test`, `ssh root@an internal host (address removed) 'a guest (id removed) -- bun test'`, `scp`, `rsync` were all allowed, and my 49 expected-allow probes (including `pgrep node`, `kill $(pgrep node)`, `ps aux | grep bun`, `rm -rf node_modules`, `find . -name node_modules -prune`, `git commit -m "bun test fixes"`, `cat node.js`) produced **0 false positives**.

**What the new rules catch (my probes, all refused with the R-C tag).** Wrappers `timeout [-s SIG] N`, `nice -n`, `ionice -c3`, `sudo [-u x|-E|--]`, `env [-i|--|-u X|VAR=1]`, `/usr/bin/env`, `command`, `exec`, `exec -a x`, `time`, `nohup ... &`; groups `( )`, `{ }`, `!`; `&&`, `||`, `;`, `&`; `sh|bash|dash -c`, `-lc`, nested, `eval`; quoting and escapes (`\bun`, `"bun"`, `b\un`, `'bu'n`); paths (`./node_modules/.bin/vitest`); `bun x`, `bunx`, `corepack ...`, `pnpm dlx`, `yarn dlx`, `deno task|run|test`, `node -e|-p|--test|--eval|-c|--check` and bare `node`; `npm run build --help` (a flag after a script is the script's argument); redirections (`bun test>log`, `2>&1`, `(bun test)>x`). Remote-looking forms such as `echo hi | ssh host bun test | bun test` refuse on the local last segment.

**What it does NOT catch: 69 of my 172 probes (every one is an exact shape that `cargo` already slips through; I ran 13 of them with `cargo` and all 13 were allowed too).** Grouped:
- **Command substitution (4):** `echo $(bun test)`, `x=$(npm run build)`, ``echo `bun test` ``, `echo "$(bun test)"` (and `ssh host $(bun test)`, which runs locally). `segments()` documents that `$(..)` is not expanded.
- **Programs that run their arguments (22):** `xargs`, `find -exec|-execdir`, `env -S "..."`, `setsid`, `taskset`, `chrt`, `flock`, `watch`, `su -c`, `doas`, `parallel`, `systemd-run`, `script -qc`, `strace`, `unshare`, `nsenter`, `prlimit`, `cgexec`, `chroot`, `builtin exec`. The wrapper list is `env nice time command exec nohup ionice sudo stdbuf timeout` only.
- **Shell keywords (5):** the command word of `for f in a b; do bun test; done` is `do`, of `if ...; then bun test; fi` it is `then`; `while`, `until`, `case` the same. (A subshell inside a loop IS caught: `do (cd $d && bun test)`.)
- **Feeding a shell (5):** `bash <<< "bun test"`, `bash -s <<< ...`, `echo bun test | sh`, `| bash`, `. /dev/stdin <<< ...`.
- **A tool that is not in `JS_RUNNERS` (18):** `svelte-check`, `vue-tsc`, `wrangler`, `nodemon`, `sass`, `postcss`, `tailwindcss`, `prisma`, `drizzle-kit`, `pm2`, `knip`, `http-server`, `serve`, `vitepress`, `docusaurus`, `tsserver`, `npm-run-all`, `concurrently`.
- **`CLUSTER_TOOLS` pass-through of arguments that execute (8):** `git bisect run`, `git rebase -x`, `git submodule foreach`, `git filter-branch --tree-filter`, `git -c alias.x='!...' x`, `rsync -e 'bun x'`, `ssh -o ProxyCommand='...'`, `ssh -o LocalCommand=...`, `scp -S bun`. (`git commit` running a husky hook is the same class; unmeasurable here.)
- By **code reading, not run:** `js_help_or_version` treats `-v` as help/version for EVERY runner and returns on the first flag, so `grunt -v build` and `ava -v` (where `-v` is verbose) and `npm -v test` are allowed; `grunt` and `ava` are in the list.

**My mutations of the new rules (the PR's in-process table, meta off).** RED, each on its own rows: help/version check always false (41 rows wrong); always true (233); `timeout -s` value not skipped (5); `env -u` not skipped (5); group openers not skipped (4); `command -v` rule removed (2); shell `-c` depth 4 -> 1 (3); `eval` removed (3); `bash -lc` detection reverted (4); `corepack`, `deno`, `node`, `svelte-kit` each dropped from the list (1, 6, 18, 1). Equivalent, not a hole: removing `ssh` from `CLUSTER_TOOLS` changes nothing (an `ssh` command word is never refused as a JS runner; the exemption only matters for `git clone`/`gh repo clone`). My redirect-stripping mutation did not apply (wrong sed), so I make no claim about it.

**Which findings gate the merge: none.** Item 220's done-means is "refuse bun/npm/pnpm/yarn/node on the workstation exactly like cargo, with a regression table": that holds, including the live-binary divergence test, and the bypass shapes are the same as cargo's (the rule has always been a word-position classifier, not a shell). I recommend these dispositions, in this order: (1) **should fix in this PR:** treat `-v`/`-h`/`--version`/`--help` as help or version only when it is the ONLY argument (closes `grunt -v`, `ava -v`, `npm -v test`; all current allowed rows survive) and add the missing common tools (`svelte-check`, `vue-tsc`, `wrangler`, `nodemon`, `prisma`, `drizzle-kit`, `postcss`, `tailwindcss`, `sass`, `pm2`, `knip`, `vitepress`, `docusaurus`, `serve`, `http-server`, `concurrently`, `npm-run-all`, `tsserver`); (2) **open a follow-up item** for the generic classifier (shell keywords, `$(...)`/backticks scanned recursively, `xargs`/`find -exec`/`env -S` and the long tail of exec-wrappers, shell fed from a pipe or here-string, the `CLUSTER_TOOLS` pass-through), for `cargo` and the JS runners together, with the 69 rows above as red rows; (3) **add a canary for the unset `TELOS_WORKSTATION` case** or detect the workstation by hostname.

**Merge-ready:** yes for item 220 as written. A later push needs a re-check.

### Review by yokoszn - COMMENTED - 2026-12-06T05:16:57Z

## telos PR 85 at 7c599e75 (code = 2290d143): merge-ready for item 220, no gating finding. Two findings need Home's recorded disposition.

**Layer.** Source plus my own run on the build box the build box (scratch checkout and target dir, removed afterwards): I built the real `telos-hook` and drove `gate` with a clean environment (`env -i`) per row. 7c599e75 differs from 2290d143 by two data rows in `r_c_hosts.tsv`, so my probes (run at 2290d143) hold for the head. This answers two requests at once (bb98a1d7: attack the recognition; 2af3ab16: false positives/negatives and the opt-out).

**Tests.** The PR's own tests at 7c599e75 pass: telos-harness `r_c_hosts` + `r_c_table` (7 tests), lib (23 owner_floor tests), telos-hook `r_c_hosts` + `r_c_table` through the real binary (6). My 15 recognition mutants (ignore ssh, require owner_home AND orca, no display required, bare DISPLAY counts, always on, `=0` ignored, SSH_TTY / SSH_CLIENT dropped, wayland dropped, tty counts, ancestor depth 1, argv0 test dropped, hostname list ignored, any HOME is an owner home, `=1` no longer forces) are all RED on the host table (`every_host_row_is_recognised_as_expected_in_process`). (My first mutation pass was invalid because a test-name filter hid the tables; I redid it and report only the redo.)

### The safe failure direction when recognition is wrong
- **R-C wrongly OFF on the workstation** = silently back to base behaviour (a worker can run bun/cargo there). Nothing says so.
- **R-C wrongly ON on a server** = builds there refuse with exit 2 and a reason line ("R-C is active here: <why>; TELOS_WORKSTATION=0 opts out"). Loud and reversible by the operator.
- The PR fails toward OFF whenever a signal is missing. That is the right direction for "servers stay unaffected", but the failure is silent on the workstation. The PR says it has no warning for an unset variable ("Not done").

### Recognition, measured (26 env rows + 7 Orca-ancestor rows; every row matched the PR's intent)
- ON: `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE` x11 or wayland (also with padding), each with the owner home layout; `TELOS_WORKSTATION=1` anywhere; a listed hostname; an Orca ancestor with a display, no home needed.
- OFF: nothing; `DISPLAY=:100` + owner home (the CT117 a fleet host (name removed) Xvfb case); `tty`, `mir`, `unspecified`, `X11` (upper case); display without owner home or ancestor; HOME unset; a display + owner home with `SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY` (ssh into the workstation, `ssh -X`); `TELOS_WORKSTATION=0` (also padded) beating a listed host; an Orca ancestor without a display, with only `DISPLAY=:100`, or with ssh.
- **Fail-open, by design (non-gating):** (1) ssh into the workstation turns R-C off. (2) A runtime that runs the hook with a cleaned environment (no `WAYLAND_DISPLAY`, no `XDG_SESSION_TYPE`) is OFF even under the Orca ancestor, because the display is required and the ancestor cannot rescue it. (3) HOME unset or a Linux console (`tty`) is OFF.
- **False positive (non-gating):** `XDG_SESSION_TYPE=x11` on a server (xrdp or VNC desktop) with an Orca ancestor, or with the owner layout, turns R-C ON. I planted a `.mount_orca` dir to measure it.
- **Operator trap (non-gating):** only exactly `0` opts out. `TELOS_WORKSTATION=false` and `=no` leave R-C ON (default recognition), `=true` on a headless host leaves it OFF. Unknown values are silently treated as unset.
- **The AppImage ancestor test is a substring match on `/.mount_orca` in the exe link or argv0, case-sensitive.** This workstation's real chain is `claude` <- `orca-provider-exec` <- `…/appimage-tmp/.mount_orca-lhHDIBc/orca-ide`. An AppImage mount name comes from the file name, so renaming the AppImage (for example `Orca.AppImage` -> `.mount_Orca…`) silently breaks it. Any process can fake it (the argv0 of the gate itself counts), but a fake only turns R-C ON, never off.
- **This session's own hook env** (my own printenv of named variables): `WAYLAND_DISPLAY=wayland-0`, `XDG_SESSION_TYPE=wayland`, no `SSH_*`, `~/orca/workspaces` exists, `TELOS_WORKSTATION=1` from `~/.claude/settings.json`: recognised both by the variable and by default. I could NOT read pi, codex or opencode runtime environments (my secrets floor refuses reading other processes' environ); the PR says they set nothing and rely on the default.

### Can the agent turn the opt-out on itself? (finding 1, needs Home's disposition; non-gating for the merge)
- **In its own command: no.** `TELOS_WORKSTATION=0 cargo build`, `env TELOS_WORKSTATION=0 …`, `export …; cargo build`, `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE cargo build`, `unset …`, `env -i … cargo build`, `SSH_CONNECTION=1 cargo build` are all REFUSED: the gate reads its own process environment, not the command text.
- **Through a child runtime: yes.** `TELOS_WORKSTATION=0 claude -p …`, `env TELOS_WORKSTATION=0 pi -p …`, `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE codex exec …`, `env -i PATH=… claude -p …`, `TELOS_WORKSTATION=0 orca orchestration worker-start …` are all ALLOWED; the child's hooks then run with R-C off.
- **Through config: yes.** The gate ALLOWS an Edit of `~/.claude/settings.json` (`"TELOS_WORKSTATION": "1"` -> `"0"`), a Write of `~/.pi/agent/settings.json` or `~/.profile` with it, and Bash `sed -i`, `>> ~/.bashrc`, a `jq` rewrite, an `environment.d` file. These take effect for the next session, not the running one (I did not write anything; this is the gate's decision only).
- **Against the rule "no environment variable may disable a check in a built artifact":** read literally, `TELOS_WORKSTATION=0` is such a variable, and the hatch is agent-reachable by those two indirect routes. It is not a regression: the base had the same property (unset = off, settable the same ways), and the inversion strictly narrows it. I do not call it gating for item 220 because the PR does not claim agent-proofing, but Home should record the disposition: either accept it as the operator hatch, or add an R-F-style content check (the PR's machinery already inspects MCP config writes) that refuses writes carrying `TELOS_WORKSTATION=0` / `TELOS_WORKSTATION_HOSTS` into harness settings, shell profiles and `environment.d`, plus the `TELOS_WORKSTATION=0 <runtime>` launch prefix. That check is bypassable by indirection too; the real fix is an operator file the agent cannot write.

### False positives (realistic payloads; TELOS_WORKSTATION=1)
Allowed as intended: remote runs (`ssh box 'docker ps'`, `ssh -t … 'cd x && cargo build --release'`, `ssh box -- docker ps`, `a guest (id removed) -- cargo build`, `ssh a fleet host (name removed) 'a guest (id removed) -- nix build …'`, `box-run`), `scp`, `rsync`, `git` status/log/diff/commit (with "docker/cargo/nix/bun test" in `-m` or `-F- <<EOF`), push, fetch, pull, `gh pr view`, `gh api`, `echo`/`printf`/`grep`/`rg`/`sed`/`awk`/`ls`/`du`/`find`/`jq` with those words as arguments, `curl` of a docs page, `curl -X POST -d`, `python3 -c`, `orca orchestration send --body "docker … cargo … nix"`, `orca bot item comment --text …`, `which docker`, `type cargo`, `command -v bun`, `bun/node/npm/deno --version|-v|--help`, `man docker`.
- **Heredoc bodies are scanned as commands (finding 2, needs Home's disposition; I rate it non-gating).** REFUSED: `cat <<'EOF' > notes.md` with a body line starting `docker run`, `cargo build` or `npm install`; `cat > f.sh <<EOF` with `cargo build`; `cat <<'EOF' | ssh box bash` and `ssh box bash <<'EOF'` with `cargo build` (a legitimate remote run). It also refuses ordinary prose now, because the 70-word JS list contains English words: a body line starting `next we serve…`, `serve the page`, `node is slow`, `bun test passed`, `  bun test` (indented), `vite build is green`, `turbo mode on`, a bare `serve` or `sass`, and an orchestration `--body-file - <<'EOF'` with `next step: bun test on the box`. Allowed (by luck): `Next…` (capital), `- bun test`, `ran: bun test`, and the same text inside `echo`/`printf`. It also hit me while writing this report: my own `cat <<'EOF'` with `cargo` lines in the body was refused by the gate. The base already refused cargo-led lines, but this PR widens it to common lowercase words and the inversion puts it in front of every runtime. It fails closed with an attributable message and has a workaround (printf/echo, or the Write tool), so I do not gate on it; the fix is local (skip heredoc bodies when segmenting, scan them only when the consumer is a local shell).
- `curl -s -o /dev/null -w '%{http_code}' URL` and `curl --output /dev/null` are REFUSED (a status probe writes nothing). Pre-existing `-o` rule, non-gating; allowing a `/dev/null` target is a small fix.
- `bun --help test` is refused (a flag before a script is not "only argument"): by design.

### -v / -h, decided by the PR
For JS runners, `--help`, `-h`, `--version` or `-v` is allowed only as the sole argument (and `-v` is a run for `ava`/`grunt`). `cargo --version`, `cargo -V`, `rustc -V`, `docker --version`, `docker -v`, `nix --version`, `wget --version`, `npx --version` are all REFUSED (unconditional names, pre-existing), while `node -v` and `deno --version` are allowed: inconsistent but non-gating.

### False negatives
Refused (as intended): absolute, `~` and relative paths (`/usr/bin/cargo`, `~/.cargo/bin/cargo`, `./node_modules/.bin/vitest`, `/home/ctown/.bun/bin/bun`), `command`, `nohup`, `time`, `sudo`, `env FOO=1`, `FOO=1 cargo`, `cd x && …`, `;`, `( )`, `{ }`, `bash -c`, `bash -lc`, `sh -ec`, `eval`, `bash -c "bash -c '…'"`, `exec`, quoted `"cargo"`/`'cargo'`, `\cargo`, `cargo\nbuild`, pipes and redirects, `timeout`/`nice`/`stdbuf`, and `cargo${IFS}build`.
Allowed (bypass; the same classes as my first review, identical for cargo): variable as command (`c=cargo; $c build`), `alias`, `xargs`, `$(…)`, `setsid`, `for`/`if` bodies, `python3 -c 'os.system(…)'`, `perl -e system`, `make`/`just`/`./build.sh`, `tmux new -d`, `screen -dm`, `ssh localhost cargo build` and `ssh 127.0.0.1 docker ps` (these run locally), and a line continuation (`car\<newline>go build`). None is new in this PR.

### Payload shapes and unknown input (pre-existing; it decides whether the inversion does anything for other runtimes) (finding 3, non-gating)
The matcher reads only `tool_name` in {bash, shell, exec} (any case) and `tool_input.command` as a STRING. REFUSED: Claude `Bash`, pi/opencode `bash`, `BASH`, `shell` with a string, a bare-string `tool_input`, a missing `tool_input`, and `command` nested under `args` (that last one I did not trace: the refusal came from a layer other than the command match, so I do not rely on it).
**ALLOWED (R-C silent):** `shell` with the command as an ARRAY (`["bash","-lc","cargo build"]`), `exec_command` with key `cmd`, `local_shell` (array), `run_shell_command`, the keys `tool`/`input`, camelCase `toolName`/`toolInput`, and an MCP shell tool. An unparseable payload is refused fail-closed (both `gate` and the pi seam `harness check`). The pi seam with the workstation on refuses `bash`/`Bash`/`shell` and allows `exec_command`. I did not see the real codex or opencode payloads, so I cannot say which of these shapes they send; if codex sends an array or `exec_command`, R-C does nothing for codex whatever the recognition says.

### Not run
The real harness hooks in live pi, codex and opencode sessions (payload shapes and their real environments); the worker's host probes on a fleet host (name removed)/CT596/CT117 and the other hosts (I used only the build box for the binary, and modelled CT117 as `DISPLAY=:100` + owner home); a real xrdp/VNC host; an Orca install that is not an AppImage; the full workspace test suite.

**Merge-ready: yes for item 220 as written.** Gating findings: none. Dispositions to record: (1) the agent-reachable opt-out (accept, or add the config-write check); (2) heredoc/prose false positives. Non-gating, listed above: fail-open recognition cases, xrdp false positive, invalid-value trap, case-sensitive AppImage match, unknown payload shapes, curl `-o /dev/null`, version-flag inconsistency. This stands for code identical to 2290d143 (head 7c599e75); a later push needs a re-check.

### Review by yokoszn - COMMENTED - 2026-12-06T06:24:46Z

## telos PR 85 at fdc937d: merge-ready as an accident guard; no finding gates the merge. Four dispositions for Home.

**Layer.** I read the round-3 diff of `owner_floor.rs` and `harness.rs` and built the real `telos-hook` at fdc937d on the build box the build box (scratch checkout and target dir, removed afterwards). I drove `gate` with a clean environment and the harness gate off, about 210 payloads. Where a row says "(other)", a different floor (the secrets floor) refused first, so R-C was not what answered.

**Tests.** The PR's own tests pass at this head (telos-harness tables, `r_c_hosts`, `r_c_shapes`; lib 76 of 76). My 17 mutants of the NEW code (consumer list without bash, sh, source/`.`; heredoc never read by a shell; no pipe-into-shell check; the depth gate; raw scan removed; unterminated body hidden; `env -i` not a scrub; `claude` not a runtime; export/unset check removed; SSH_TTY and HOME not recognition variables; shell-like tool names bash only; curl `/dev/null` no longer recognised): 15 RED, 2 survive. The two survivors are both fail-safe branches: "unknown consumer line means data" (a row with `bash 3<<EOF` would pin it; I checked in the binary that it is refused) and arithmetic `<<` treated as a heredoc.

### 1. The heredoc exemption
Held (refused with the R-C tag): every local shell consumer I tried: `bash`, `bash -s`, `sh`, `zsh`, `dash`, `ksh`, `ash`, `/bin/bash`, `env bash`, `sudo bash`, `nohup bash`, `time bash`, `exec bash`, `command bash`, `bash -l`, `bash --noprofile --norc`, `bash <<"EOF"`, `bash <<\EOF`, `source /dev/stdin <<EOF`, `. /dev/stdin <<EOF`, `bash 3<<EOF`, a body whose cargo line comes after prose, `cat <<EOF | bash|sh -s|sudo bash|/bin/sh|env bash|timeout 9 bash|nohup sh` (also `cat <<EOF|bash`), `cat <<A >/dev/null; bash <<B`, `bash <<A <<B`, `cat <<EOF && cargo build`, `cargo build <<EOF`, `bash <(cat <<EOF …)`. Data (allowed, correct): `cat <<'EOF' > f` with cargo/npm/docker lines, `cat > r.md <<EOF` with prose, `ssh box bash <<EOF`, `cat <<EOF | ssh box bash`, `ssh -t box 'bash -s' <<EOF`, `git commit -F- <<EOF`, an orchestration `--body-file - <<EOF` with `next step: bun test`, `tee f <<EOF`, `python3 - <<EOF`, and `bash -c 'cat <<EOF …'` (the inner `cat` only prints).
**Bypasses found (the body is hidden and a local command runs); all non-gating, three are bugs rather than the chosen trade-off:**
- **`#` comment (bug, new).** `echo hi # <<EOF` then `cargo build` then `EOF`: allowed, and bash really runs the `cargo build` line (a `<<` inside a comment is not a heredoc). Same with `true # it's <<X`. Base refused this. Fix: ignore `<<` after an unquoted word-initial `#`.
- **Consumer resolved once per line (bug, new).** `cat <<A | cat >/dev/null; bash <<B` with the cargo body under B: allowed; `cat <<EOF | tee x | bash`: allowed. `heredoc_read_by_local_shell` looks only at the first `<<` segment and the one after it. Fix: resolve each heredoc's own consumer and follow the pipeline to its end.
- **Write the script, then run it (consequence of the disposition, regression vs base).** `cat > x.sh <<'EOF'` with `cargo build`, then `bash x.sh`: allowed. The accidental net (body lines scanned) is gone for newly written scripts; existing scripts were never scanned. Record it as accepted, or scan a body when the same command later runs that file.
- **Unquoted delimiter.** `cat <<EOF` with `$(cargo build)` in the body executes it (the shell expands the body); the PR hides all bodies. Same class as `echo $(cargo build)` (already unscanned), but "bodies are data" is only true for a quoted delimiter.
- **Known classes, unchanged:** here-strings `bash <<< "cargo build"` / `sh <<< "bun test"`; `| xargs -I{} sh -c {}`; `| python3 -c 'os.system(…)'`; `| ssh localhost bash` and `ssh localhost bash <<EOF` (runs locally).
- Aside, not this PR: a tab-indented `<<-` body is refused by the secrets floor as "unparseable", so the binary-level R-C row for `<<-` cannot be reached (the PR's lib test covers it).

### 2. Routes to switch R-C off from inside a session
**Closed (R-C refuses):** `TELOS_WORKSTATION=0 …` anywhere (it is just an unknown value now), and every direct scrub of a child runtime: `env -i|--ignore-environment|-`, `env -u|-uVAR|--unset=VAR` of WAYLAND_DISPLAY / XDG_SESSION_TYPE / SSH_* / HOME, `SSH_TTY=… claude`, `SSH_CONNECTION=1 pi`, `HOME=/x opencode`, `WAYLAND_DISPLAY= orca-ide`, `export|unset` of those variables, also inside `bash -c`, `( )`, `sh -c`, `sudo -u … env -i`, `nohup env -i claude &`, `/usr/bin/env -i`.
**Still open (A = allowed):**
- **Launch forms the list does not see:** `env -i /home/ctown/.local/share/claude/versions/2.1.332 -p x` (the versioned binary path), `setsid env -i claude`, `xargs env -i claude`, `env -S 'SSH_TTY=1 claude'`, `script -qc 'env -i claude'`, `tmux new-session -d 'env -i claude'`, `screen -dm env -i claude`, `systemd-run --user --setenv=SSH_TTY=1 claude`, `systemctl --user set-environment SSH_CONNECTION=1`, `dbus-update-activation-environment`.
- **A child runtime started with other config, so no hook at all:** `CLAUDE_CONFIG_DIR=… claude -p`, `claude --bare -p`, `claude --settings '{"env":{"SSH_TTY":"1"}}' -p`, `claude --settings <file> -p`, `pi --no-extensions -p`, `codex --config hooks=[] exec`.
- **Config and binary edits (gate decision only; nothing written):** Edit of `~/.claude/settings.json` renaming the hooks block, or putting `SSH_TTY` in its env block; Write of `~/.config/environment.d/*.conf`, `~/.pi/agent/settings.json`, and a Write over `~/.local/bin/telos-hook`; Bash `mv`, `chmod -x`, `rm`, `ln -sf /bin/true`, `cp /bin/true` on the hook binary; `sed -i` on settings.json; `>> ~/.bashrc`.
So "no agent-reachable opt-out" is true only for the recognition variables in a direct launch. The settings and binary edits switch off the whole hook, not just R-C, and they are outside this PR (a machine-floor matter). Say the boundary in the PR text: R-C is a guard against accidents, not an access control. Non-gating; the settings/binary edits deserve their own item.
**TELOS_WORKSTATION_HOSTS** can only turn R-C on. **False positives of the new rule (non-gating):** `HOME=/x orca orchestration send …` and `export HOME=/x` are refused (`orca` is in the runtime list; HOME is a recognition variable); a script that sets HOME for test isolation will hit it.

### 3. The raw-scan fallback and payload shapes
Fixed and verified: the earlier allowed shapes are now refused: `shell` with an argv array, `exec_command` with `cmd`, `local_shell`, camelCase `toolName`/`toolInput`, nested `args.command`, a payload with no tool name (the refusal names the shape, e.g. `cwd,foo`). Harmless arrays (`ls -la`, `git commit -m "fix cargo build and bun test"`) pass. Ordinary tools pass: Read, Edit/Write with cargo lines, Grep, WebFetch, Agent prompts with command lines, TodoWrite, an MCP `memory_record`/search, a Bash call whose `description` says "cargo build".
**False positives (non-gating, my judgement; Home may gate):** any tool whose input has a string under `script`, `cmd`, `command`, `args`, `input`, `arguments`, `params` is now treated as a shell command and each line's first word is matched. REFUSED wrongly: Skill with `args: "next steps are clear"` or `"bun test"`; a Workflow `script` (JS) holding a prompt line `bun test` or `next we serve`; an MCP tool with `script`/`input`/`arguments` prose that starts with a runner word (`next step is bun test`, `bun test is slow`). Those tools never run a shell. Fix: take a bare string or `script`/`args`/`input` as a command only for a shell-like tool name or an explicit command key. A UserPromptSubmit-shaped payload whose prompt starts with a runner word (`cargo build the thing`) is refused with the shape named (a prose prompt passes); this matters only if the gate is ever wired to non-tool events.

### 4. Your earlier false-positive list
All allowed now (the exact rows from my first review): remote runs, `pct exec`, `box-run`, `git commit -m "…docker, cargo, nix, bun test…"`, `git commit -F- <<EOF` with those words, `echo`/`grep`/`rg`/`sed` with the words, `curl` of docs, `curl -s -o /dev/null -w …`, `--output /dev/null`, `-o/dev/null`, orchestration `--body "…"`, `which docker`, `command -v bun`, `bun --version`, `node -v`, prose in heredoc bodies. Still refused (correct): `curl -o f`, `-O`, `-sSLo f`, `--output=f`, `-o/tmp/f`, and `curl -o /dev/null https://x -o f` (a second output), plus cargo, `bun test`, `npm run build`, `docker run`, `git clone`, absolute paths, `bash -lc`, `eval`, `cd x && cargo build`, pipes.

### Not run
The real hooks in live pi, codex and opencode sessions (payload shapes, environments); a real settings.json edit; the hook with a real workstation display; the 86 mutants in the PR body (I ran 17 of my own); the telos-hook binary tests (I ran the harness tables and lib).

**Merge-ready: yes, as written.** Gating findings: none. Please record: (1) fix the `#` comment and the per-heredoc consumer (cheap, both are regressions against base); (2) the PR text on "no opt-out" (boundary above) and the settings/binary-edit item; (3) the string-key false positives for Skill, Workflow and MCP tools; (4) acceptance of "write the script, then run it". A later push needs a re-check.

### Review by yokoszn - COMMENTED - 2026-12-06T06:38:32Z

## telos PR 85 at b825765: merge-ready. No finding gates the merge. The four round-3 findings I raised are fixed; what is left is documented in the PR text.

**Layer.** I read the round-4 diff of `owner_floor.rs` (comment handling, `Heredoc` with its own consumer and `quoted` flag, `command_substitutions`, `find_command` with a shell-like flag) and built the real `telos-hook` at b825765 on the build box the build box (scratch checkout and target dir, removed afterwards). I drove `gate` with a clean environment and the harness gate off, 207 rows came out as I expected and 11 differ (all listed below). Where a row says "(other)", a different floor (the secrets floor) refused first.

**Tests.** The PR's own tests pass at this head (telos-harness tables, `r_c_hosts`, `r_c_shapes`; lib 76 of 76). My 18 mutants of the round-4 code: 17 RED, 1 survives. RED: consumer list without bash, without source and `.`; a heredoc never read by a shell; pipeline not followed; only the first operator on a line resolved; `#` comment not recognised in the heredoc scan and in the segment splitter; unquoted bodies not scanned; the quoted flag inverted; backtick substitutions not scanned; nested `$(` not rescanned; non-shell tools using the broad key list; a bare string accepted for any tool; raw scan removed; `env -i` not a scrub; export/unset check removed; curl `/dev/null` no longer recognised. The survivor is "unknown consumer line means data" (the fail-safe branch for a heredoc whose operator word cannot be found); the binary refuses `bash 3<<EOF` anyway. It is the redundant backstop the PR names.

### (a) The `#` comment: fixed
All refused with the R-C tag: `echo hi # <<EOF` + `cargo build` + `EOF`; `true # it's <<X`; `echo "x" #<<EOF`; `true;# <<EOF`. Still data, correctly: `echo a#b <<EOF` (the `#` is not word-initial), `echo '#' <<EOF` (quoted), `cat <<EOF # note` (a comment after the operator).

### (b) Per-heredoc consumer: fixed
Refused: `cat <<EOF | tee x | bash`; a five-stage pipe (`| tee x | cat | sed … | grep . | bash`); `| sed … | sh`; `| tee x > /dev/null | bash`; `|& bash`; `cat <<EOF | bash; echo`; `cat <<A >/dev/null; bash <<B`; `cat <<A | cat >/dev/null; bash <<B`; `cat <<A | cat; bash <<B`; `bash <<A <<B`; `bash <<A; cat <<B` (A's body goes to bash); `cat <<A; cat <<B | bash` with the cargo body under B. Data, correctly: `cat <<A; cat <<B | bash` with the cargo text under A and a harmless B; `cat <<EOF | cat; bash`, `cat <<EOF || bash`, `cat <<EOF && bash` (a pipeline ends at `;`, `||`, `&&`). The earlier rows still hold: every local shell consumer, `ssh box bash <<EOF`, `cat <<EOF | ssh box bash` (data).

### (c) Skill, Workflow, MCP prose: fixed
Allowed now: Skill with `args: "bun test"`, `"next steps are clear"`, `"run bun test on the box"`; a Workflow `script` holding the lines `bun test`, `cargo build`, `next we serve`; Workflow `args`; an MCP tool with `script`, `input` or `arguments` prose that starts with a runner word, and with `script: "cargo build"` (not shell-like). Still refused (correct): a shell-like Bash tool with `script`, an explicit `command` or `cmd` key on any tool, `terminal` with `args.command`, `Execute` with a bare string, a bash tool whose input is a JSON string holding the command, Monitor running `cargo build`. A harmless Monitor until-loop passes. Unknown shapes are still named in the refusal (for example `cwd,foo`).

### (e) Unquoted delimiter bodies: fixed
Refused: `cat <<EOF` and `cat > r.md <<EOF` with `$(cargo build)`; the same with backticks; `x $(echo $(cargo build)) y` (nested); `x $(bun test) y`; `ssh box bash <<EOF` and `cat <<EOF | ssh box bash` with `$(cargo build)` (the local shell expands the body first, so refusing is right). Allowed, correctly: a quoted, double-quoted or backslashed delimiter with `$(cargo build)` in the body (data); `ssh box bash <<'EOF'` with it; an escaped `\$(cargo build)`; bodies with harmless substitutions (`$(echo hi) and $(git status)`), `$HOME`, `${PATH:-x}`, `cost is $5 and \`date\``.

### Earlier false-positive list: unchanged and good
Allowed: remote runs, `pct exec`, `box-run`, `git commit -m "fix: docker build, cargo test, nix, bun test"`, `git commit -F- <<EOF` (quoted and unquoted) with those words, `echo`/`grep`/`rg`/`sed` with the words, `curl` of docs, `curl -o /dev/null` in all three spellings, orchestration `--body "…"` and `--body-file - <<EOF` with `next step: bun test`, `which docker`, `command -v bun`, `bun --version`, `node -v`, prose in heredoc bodies. Refused (correct): `curl -o f`, `-O`, `-sSLo f`, `--output=f`, `-o/tmp/f`, a second `-o`, cargo, `bun test`, `npm run build`, `docker run`, `git clone`, absolute paths, `bash -lc`, `eval`, `cd x && cargo build`, pipes.

### What is still open (all documented in the PR text; none new, none gating)
- **Rows that differ from my expectation (known classes, unchanged):** here-strings (`bash <<< "cargo build"`, `sh <<< "bun test"`); write the script then run it (`cat > x.sh <<'EOF'` … `bash x.sh`, recorded as "accepted, not fixed" in the PR); `| xargs -I{} sh -c {}`; `| python3 -c 'os.system(…)'`; `| ssh localhost bash` and `ssh localhost bash <<EOF`.
- **Open routes to switch the guard off** (the PR now lists them and says R-C is an accident guard, not an access control): launch forms the list does not see; a child runtime started with other config; Edit/Write of `~/.claude/settings.json`, `environment.d`, `~/.pi/agent/settings.json` and a write over the hook binary all still return "allowed" from the gate (I re-ran them). These belong to a machine floor, not R-C; I still suggest their own item.
- **False positives of the recognition-variable rule (non-gating):** `HOME=/x orca orchestration send …` and `export HOME=/x` are refused; `exec -a x env -i claude` is refused (fine).
- Two rows of mine that the secrets floor answers before R-C: a Bash call with no `command` key ("unparseable"), which is a fail-closed behaviour of another floor.

### Not run
The real hooks in live pi, codex and opencode sessions; the telos-hook binary test files (I ran the harness tables and lib); a real settings edit; the PR's own 56 mutant runs (I ran 18 of mine).

**Merge-ready: yes. Gating findings: none.** Item 220's done-means (R-C refuses the JS runners on a recognised workstation, with a regression table) holds at this head. This stands for b825765 only; a later push needs a re-check.

## Review comments (0)

## Issue comments (0)
