# Superseded — moved to `legacy/` 2026-09-21

Everything in this directory is the original "SubZeroClaw" content that used
to live at the repo root: `Agent_loop.s`, `agent_loop_elf_emitter.py`
(the 469-line hand-written x86-64 machine-code ELF emitter), the emitted
`agent_loop.elf` binary, `bench/` (benchmark logs/results), and the original
`README.md`.

Investigated 2026-09-21 (see `github.com/Ptyktos/conduit`'s `TIM-SPEC.md`,
Part 4.6 T7 and the Part 5 addendum) and confirmed to have zero live
dependents, zero Rust, zero `Cargo.toml`, no compiler in its build path at
all — the binary is machine code written byte-by-byte by a Python script,
with no heap allocator, no libc, no Rust runtime of any kind. It is a
completed experiment, not a foundation the rest of this repo builds on.

Per that investigation's own conclusion: this is a genuine structural
no-fit for further extension, not a hard case to push through. It is kept
here, unmodified, so the history and the benchmark evidence are not lost —
not because anything at the repo root depends on it.

**The repo root is now the real thing**: a reusable Rust agent-loop core
crate, extracted from `github.com/Ptyktos/syndesi`'s actual production
agent loop (`src/loop_/control.rs`, `src/agent.rs`'s `CodeAction`
dispatch, `PendingToolLoop`/`run_tool_batch`), per TIM-SPEC.md T9. See the
root `README.md` for what that crate actually is.
