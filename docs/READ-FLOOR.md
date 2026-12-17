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
   `telos-hook 0.1.0 (read-floor 1)`. The live binary predates this: it has no `version` command, so
   `telos-hook version` prints `unknown command version` plus the usage text on stdout and exits 0. Do not treat
   exit 0 as proof of the new build; require the output to contain `read-floor 1`.
3. Install side by side, then swap atomically after a smoke test (do not overwrite a binary other sessions use
   without checking it): `install -m755 new ~/.local/bin/telos-hook.next && ~/.local/bin/telos-hook.next version | grep -q "read-floor 1" &&
   mv -f ~/.local/bin/telos-hook.next ~/.local/bin/telos-hook` (keep the old one as `telos-hook.bak-pre-read-floor`).
4. Claude Code: in `~/.claude/settings.json` change the telos-hook PreToolUse matcher
   `Bash|Edit|Write|NotebookEdit` to `Bash|Read|Grep|Glob|Monitor|NotebookRead|Edit|Write|NotebookEdit`. Until the
   binary is swapped the extra matches are no-ops (the old gate abstains on unknown tools), so the order is safe
   either way.
5. Pi: peregrine-governance already calls `<HARNESS_BIN> harness check --runtime pi --tool T --input JSON` for every
   tool, and expects `{"decision","reason"}`. Set `TELOS_HARNESS_BIN=telos-hook` (the extension's default is
   `intent`) and no TypeScript changes. Note for that lane: `policySeam` returns `null` (= allow) when the binary is
   absent or errors, so a missing binary silently disables this floor for Pi; that fallthrough is fail-open.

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
