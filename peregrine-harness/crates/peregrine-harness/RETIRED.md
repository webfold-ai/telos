# RETIRED — this crate is the old harness engine

`crates/peregrine-agent-harness` builds the binary named `syndesi`, which implemented
`syndesi harness generate|state|verify|phase` and wrote a **repo-root**
`<repo>/.harness/harness.json` + `.harness/HARNESS.md`.

That design is retired (Operately `retire-harness-harness-md-D8wBFlkQJrwChxevsilHEG`):

* one slot per checkout meant two concurrent tasks in one repository overwrote each
  other's constraint list, and a merge could carry a second divergent slot (this
  repository held both `.harness/` and `.harness.merged/`);
* it put generated files in working trees, which is why `harness-isolate-post.sh`
  existed to hide `.harness/` from `git status` with `skip-worktree`;
* the engine's own `harness auth` had been deleted, so the bash gate that shelled out
  to it was re-implementing a policy the engine no longer had.

The live engine is `telos-harness` in **webfold-ai/telos** (PR #34): a harness keyed by
`(task_id | session_id, repo)`, stored in `iotadb-log` outside every repository, one
durable log per key, exposed as

```
telos-hook harness generate|state|phase|verify|auth|render|keys
telos-hook gate                  # the PreToolUse gate; exit 0 allows, exit 2 refuses
telos-hook harness-mcp           # the same API as an MCP server, which conduit federates
```

**Do not add a new caller of this crate, and do not re-implement its output format.**
`src/cmd/gate.rs` used to shell out to it and now reads `telos-hook harness state --json`
instead; a second writer of `.harness/` is the defect this retirement exists to remove.

Deleting the crate outright is an owner decision — it is source, not a `.harness/`
artifact, and it is not referenced by any workflow, justfile or script in this
repository (checked 2026-11-27: `.github/workflows/*`, `justfile`, `scripts/`).
