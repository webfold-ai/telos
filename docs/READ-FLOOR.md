# The read floor

The standing rule is "secrets are never read, written or committed". `auth::floor_trip` made that mechanical for
Edit/Write only. The read floor (`telos-harness/src/read_floor.rs`) makes it mechanical for the tools that **read**:
`Bash`, `Read`, `Grep` (and `Monitor`, `NotebookRead`) and the Pi spellings `bash`, `read`, `grep`.

Policy is Rust, in `telos-harness` beside `floor_trip`/`destructive`. `telos-hook gate` and
`telos-hook harness check` are thin bindings over `read_floor::check` (R16, R23: no new Python or shell checker).

Its row in the inventory of every floor (where it lives, its recorded false positives, its verdict) and in the deployed
target architecture: [`harness-policy/floors-as-data.md`](harness-policy/floors-as-data.md),
[`harness-policy/target-architecture.md`](harness-policy/target-architecture.md).

## What is refused

A path is a secret by **component**, not substring (so `.gitignore`, `.github`, `CLAUDE.md`, `.env.example` and
`id_ed25519.pub` stay readable): `.env*` (except `.example/.sample/.template/.dist`), `*.pem *.key *.p12 *.pfx
*.keystore *.jks *.ppk *.kdbx`, `id_*`, `*credentials*`, `client_secret*`, `secrets/`, `.ssh/ .aws/ .gnupg/ .kube/
.azure/ .password-store/ keyrings/`, `~/.config/gh/hosts.yml`, `~/.docker/config.json`, gcloud config, `.netrc .pgpass
.git-credentials .npmrc .pypirc`, `/proc/*/environ`.

For `Bash` the command is tokenised as a shell would (quotes, `\cat`, `$'..'`, `$(..)`, backticks, `<(..)`, heredoc
bodies, redirections, `cd`, `VAR=value`, `for x in ..`, `bash -c`, `eval`, `env`/`nice`/`timeout`/`nohup`, `xargs`,
`find -exec`, globs, braces, `~`/`$HOME`) and every operand is resolved lexically and through symlinks. Refused:

- any operand of a non-listing command that resolves to a secret path (`cat`, `cp`, `scp`, `tar`, `curl @file`,
  `git show HEAD:.env`, `git add .env`, `docker --env-file`, ...), and any redirection from or to one;
- a content reader (`cat`, `grep`, `cp`, `curl`, ...) handed an operand it cannot resolve (`$(...)`, unknown variable,
  fed by `xargs`/`find -exec`): it could be a secret, so fail closed;
- recursive readers over `$HOME` or an ancestor of it (`grep -r x ~`, `rg x` with cwd at home, `tar c ~`);
- environment dumps (`env`, `printenv`, `export -p`, `set`, `declare -p`) and printing a secret-named variable
  (`echo $API_TOKEN`);
- commands whose purpose is to print a credential (`gh auth token`, `gpg --export-secret-keys`,
  `kubectl config view --raw`, `aws configure export-credentials`, `git credential fill`, ...);
- interpreters (`python -c`, `node -e`, `perl`, `awk`, `sed`) handed text that names a secret location;
- anything that does not parse (unbalanced quote, parenthesis, heredoc): fail closed.

Allowed without comment: `ls`/`stat`/`test -e`/`[ -f ]` of a secret name (existence and names, no content),
`ls ~/.ssh`, `find` listings, `Glob`, text that merely *mentions* a secret (`grep -n '\.env' src/x.rs`,
`git commit -m "block .env reads"`, `gh pr create --body "..~/.ssh.."`, heredoc bodies).

Refusals name the path or variable, never any content: `[secrets-floor] blocked (secret-path): `.env` is an
environment file. Rank 0: ...`.

## Behaviour of the gate

The read floor runs **first** in `telos-hook gate`: before the repository, task-key and read-only allowances, and
**not** behind `TELOS_HARNESS_GATE=off`. An unreadable or unparseable payload is refused (exit 2). Unknown tools
(`mcp__*`) are not judged.

## Install

1. Build: `box-run . -- cargo build --release -p telos-hook` (one package; `df -m /` first).
2. Version check, like with like: `telos-hook version` and `telos-hook harness version` print the same line,
   `telos-hook 0.1.0 (read-floor 1, policy-reader 1)`. The live binary predates this: it has no `version` command, so
   `telos-hook version` prints `unknown command version` plus the usage text on stdout and exits 0. Do not treat
   exit 0 as proof of the new build; require the output to contain `policy-reader 1`.
3. Deploy the policy, not a rebuild. Since T4 the hook embeds no policy data: a change to a floor's table (the model
   pools, the loop phrases, the placement map, the remote-build record, the destructive classes, the rule texts) is
   a change to `policy/harness-policy.toml` in caretaker - a pull request, the forge's review, `caretakerctl policy
   sign`, `policy apply` with a receipt - and a deployment of the directory the hook reads at every start
   ([`harness-policy/deployed-policy.md`](harness-policy/deployed-policy.md)); the same binary judges by the new
   table at its next start, and every refusal names the artefact's digest and the receipt. No rebuild, no install,
   per change: `telos-hook policy status` is the check.

   Until T6 (meshd) and T7 (the unit) write that directory, its test-harness form is
   `telos-hook policy deploy --from <caretaker repo> --to <deployment dir>`, run as root into a root-owned directory:
   it copies the repository's `.caretaker/policy/` with the latest applied receipt as the pointer, writes no keys
   (the trusted keys are the root-owned anchor `/etc/telos-policy/keys`, which only the owner places), and reads
   what it wrote back the way the hook does. The
   hook BINARY itself still travels by hand until the unit carries it (the step this replaces, kept for that case
   only: `install -m755 new ~/.local/bin/telos-hook.next && ~/.local/bin/telos-hook.next version | grep -q "policy-reader 1" &&
   mv -f ~/.local/bin/telos-hook.next ~/.local/bin/telos-hook`, keeping the old one as `telos-hook.bak-pre-read-floor`) - a
   code change to the hook, not a policy change.
4. Claude Code: in `~/.claude/settings.json` change the telos-hook PreToolUse matcher
   `Bash|Edit|Write|NotebookEdit` to `Bash|Read|Grep|Glob|Monitor|NotebookRead|Edit|Write|NotebookEdit`. Until the
   binary is swapped the extra matches are no-ops (the old gate abstains on unknown tools), so the order is safe
   either way.
5. Pi: peregrine-governance calls `telos-hook harness pi-floor --tool T --input JSON` for every tool, and expects
   `{"decision","reason"}`. `pi-floor` is this check plus the adapter's workflow floors, which are Rust now (item
   653: the write boundary, the lane, commit and completion-claim rules) and the shared task-binding and
   read-only floor in `telos-harness/src/task_binding.rs` (item 996, used by native Telos too);
   `telos-hook/src/harness/pi_floors.rs` and `binding.rs`; `rules.ts` is deleted). Set `TELOS_HOOK_BIN` (or put
   `telos-hook` on `PATH`). Since T4 the Pi seam runs the floors in the gate's order - the read floor first, then
   the policy in force, the owner floor, and the Rust destructive half on the command position. Note for that lane:
   `policySeam` returns `null` (= allow) when the binary is absent or errors, so a missing binary silently disables
   these floors for Pi; that fallthrough is fail-open, and the adapter carries no rule of its own any more. The
   post-tool half - the `tool_result` handler that passes every result through `telos-hook post-tool` - is
   [`OUTPUT-REDACTION.md`](OUTPUT-REDACTION.md)'s Pi row; the reference handler is
   `telos-hook/tests/fixtures/pi-profile/extensions/telos-post-tool-seam/index.ts`.

## Worker task binding and the pre-bind read allowance (item 996)

A dispatched worker seat may read before it calls `bind_task`, but every write-class call is refused with the
same repair: `Call bind_task with the task id from your brief, then retry`. Brief prose, coordinator mail, a
launch record and a tool argument claiming a task do not count. The floor is shared by Pi and native Telos;
unknown tools and commands are writes. A verified record without its durable `task_bound` receipt does not open
writes, and an unverified brief auto-bind is refused.

The explicit pre-bind read surface is the closed table in `telos-harness/src/auth.rs` and the native read tools
`read`, `grep`, `glob`, `lsp_diagnostics`, `think` and `webfetch`. It includes:

- filesystem inspection such as `ls`, `cat`, `head`, `tail`, `wc`, `grep`, `rg`, `pwd`, `stat`, `file`, `du`,
  `df`, `free`, `date`, `which`, `type`, `diff`, `sort`, `jq`, `sha256sum` and `cmp`; `find`/`fd` without
  delete or exec primaries, `sed` without `-i`, `awk` without a redirect, `tar -t`, and `unzip -l`/`-t`;
- git `status`, `log`, `diff`, `show`, `rev-parse`, `ls-files`, `ls-tree`, `describe`, `blame`, `cat-file`,
  `grep`, `shortlog` and `merge-base`, plus read-only `branch`/`remote` forms and `worktree list` (`fetch`,
  branch creation and remote mutation are writes);
- `gh api` GET without fields or input, `gh pr view|checks|diff|list`, `gh repo view|list`, `gh run list|view`
  and `gh release view|list`;
- Orca `status`, bot and terminal reads, `worktree ps|list`, `repo list`, `agent read`, `skills get`, and
  `orchestration check|inbox|task-list|dispatch-show|worker-show|worker-read`. Orchestration `send`, `ask`,
  `reply`, `task-update` and worker-lifecycle mutations are writes;
- harness `binding`, `state`, `verify`, `check` and `keys`, plus the actual `bind` route that repairs the seat.

Every redirection is a write, and a command not in these tables is a write. The secret floor still runs first,
so a read allowance never authorizes reading a credential.

The binding call and each write decision are journalled in the keyed harness store. Native receipts are
`binding_receipt` events in the session log; Pi uses the sibling `.binding` log and `telos-hook harness binding`
prints `bound_at`, `chronology.binding.at_unix_ms`, `chronology.first_write.at_unix_ms` and
`chronology.bound_before_first_write` from append order. A write accepted
before its matching bind reads false. Receipt append failure refuses the operation. Deployment is only the
signed route: a reviewed caretaker policy PR, `caretakerctl policy sign`, `policy apply` with its receipt, then
the item 929 meshd/Galvanize distribution and `telos-hook policy status` verification. No hand-run hook install
is part of this change; until that route deploys it, the coordinator transcript check and immediate fencing of
an unbound seat remain the containment, including for the adapter fail-open noted above.

## Gate-off and exit codes

The floor runs before `TELOS_HARNESS_GATE=off` is read, and an unreadable or unparseable payload is refused, so
the gate-off escape hatch no longer bypasses secret paths (it still skips the harness freshness checks, as before).
`telos-hook harness check` prints `{"decision":...}` and its exit code mirrors the decision: allow 0, deny 2. A
caller that reads only the exit code fails closed. Caveat for Pi's current `policySeam`: it uses `execFile`, which
throws on a non-zero exit, and its `catch` returns `null` (allow). It must read `err.stdout` (or the exit code 2)
in the catch, otherwise the deny is lost. That is a TypeScript change in the Pi lane.

## Tests

`telos-hook/tests/read_floor_cases.rs` runs the real binary over a table of payloads against a fake `HOME`
(sentinel contents; no real credential is ever read). A BLOCK case must exit 2 *with the `[secrets-floor]` tag*;
each BLOCK case runs with the harness gate on and with `TELOS_HARNESS_GATE=off`. No output may contain a sentinel.
`TELOS_HOOK_UNDER_TEST=<binary> RF_REPORT_ONLY=1` runs the same table against another build (base, live).

## Residual (not closed; a pre-exec operand gate cannot see these)

- inside script files (`python3 x.py`, `make`, `npm run`, `bash x.sh`) and strings an interpreter builds at run time
  (`open('.s'+'sh/id')`); only a literal secret name in an interpreter argument is caught;
- git history and unscoped `git diff` / `git log -p` / `git grep` over a tracked secret;
- tools not routed through this hook (MCP file readers, other agents' own tools);
- time-of-check/time-of-use: a symlink or hardlink created between the check and the exec;
- recursive `grep -r` / `rg` in a repository that contains a secret (only the `$HOME`-ancestor case is refused;
  `rg` skips dotfiles anyway, `grep -r` does not);
- known false positives (refused, by design): `find ... -exec cat {} \;`, `ls | xargs wc`, `cat "$(pwd)/f"`,
  `ssh -i ~/.ssh/key host`, any reader given `$VAR` the command did not itself assign.
