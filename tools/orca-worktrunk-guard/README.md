# Worktrunk guard

An Orca hook plugin (`src/worker.ts`) on the `terminal.send` hook: before Orca,
the CLI or a plugin types text into a terminal, this worker refuses raw
worktree mutations and passes the compliant route through.

- **Required path:** worktrunk (`wt switch --create`, `wt merge`, `wt remove`).
- **Refused:** `git worktree add|remove|move|prune|lock|unlock|repair` (and the
  same behind `git -C <dir>`), and `orca worktree create|rm`.
- **Unchanged:** reading (`git worktree list`, `orca worktree list`), `wt`
  commands and everything else.

`"onError": "deny"` in `orca-plugin.json` makes a crash or timeout refuse the
send too, so the guard fails closed. `orca plugin test .` runs the two controls
in `src/worker.test.ts` with `orca/testing`: one that each refused command is
denied, one that worktrunk and ordinary commands continue unchanged.

## Install (reviewed config change, not done by the worker)

Loading or enabling a code plugin needs an explicit approval:

```sh
orca plugin validate .
orca plugin install . --approve <fingerprint>   # Orca prints the fingerprint
```

## Develop

```sh
orca plugin validate .
orca plugin test .
orca plugin dev watch .
```
