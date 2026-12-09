# Hook install receipts

Append-only. One section per install of the workstation hook `~/.local/bin/telos-hook`, the one file every
harness on the owner's workstation invokes as a fresh process per tool call (Claude Code's `PreToolUse`, Pi's
`peregrine-governance` seam `harness check --runtime pi`, codex). A binary's identity is the sha256 of the file, never
the version line: `telos-hook 0.1.0 (read-floor 1)` names no commit. Each section states the commit it describes and
was checked against that commit's tree.

| installed at (UTC)     | commit      | sha256 (first 16) | bytes   | section                         |
|------------------------|-------------|-------------------|---------|---------------------------------|
| 2026-12-09T04:27:59Z   | `92dd6c3`   | `8129d64c74c87b92` | 1879120 | item 220 read-floor build (kept as `telos-hook.bak-pre-rx`) |
| 2026-12-09T15:51:42Z   | `da069f1e`  | `752c5917e0cc852b` | 1917640 | the R-X install, below          |

## 2026-12-09T15:51:42Z - the R-X install (Orca item 308, last step of pattern P1)

Lane `sweep-308-hook-install`, dispatch `ctx_0eaeabe3b2bf`, Operately task `item-308-telos-half-r-x-DfHGIIAG2dUoqMCa0Fw45H`.
Built from `webfold-ai/telos` main `da069f1e47761ea0d882a9da21e60aa900e4ea2a`, which carries the R-X floor (#91,
`71ab836a`), the semver re-pin (#94, `63741ddd`) and the -p scoping / `max N rounds` follow-up (#95, `4b352aaa`,
`46135a64`). The previous binary predates all three, so a brief carrying any refused table row passed its `write`
gate. Raw receipts: `docs/receipts/2026-12-09-rx-install/`.

### Build and test on the box (one round trip)

`tools/owner-floors/hook-box-gate.sh` through `box-run`, a fresh mirror, `cargo 1.96.0`, glibc 2.39:

| step                                  | rc | wall   | count                                                            | log               |
|---------------------------------------|----|--------|------------------------------------------------------------------|-------------------|
| `cargo build --release -p telos-hook` | 0  | 21.42 s| 77 crates compiled                                                | `box-build.txt`   |
| `cargo test --release -p telos-hook`  | 0  | 31 s   | **88 passed / 0 failed** over 13 test binaries; `r_x_table` **6 / 0** | `box-test.txt`    |

The two logs are committed as `.txt` (`box-build.txt` 2617 bytes, `box-test.txt` 9632 bytes) because the repository
ignores `*.log`. They are MASKED copies: any `[gate] host=<name> cwd=<path>` banner field is masked (no such banner
line is present in either log - `host` becomes `the build box` and an absolute path `<mirror>` wherever one appears),
and, in the logs themselves, two directories are masked by name: `<mirror>` is the build-mirror directory (the
directory under a home directory where the sources were mirrored on the build box) and `<target>` is the cargo target
directory under the same home; any other home-directory prefix is masked to `~`. `<mirror>` stands on 5 lines (4 in
`box-build.txt`, 1 in `box-test.txt`) and `<target>` on 12 (all in `box-test.txt`); no line was added or removed (78
and 174 before and after). Nothing else is changed; the counts above are read from them.

Parity with the #95 gate line recorded on item 308 (whole hook 88 / 0, `r_x_table` 6 / 0). `ldd` on the box and on
the workstation (glibc 2.41) resolves `libc.so.6`, `ld-linux-x86-64.so.2` and `libgcc_s.so.1`; no other library.

### Re-probe before the swap (`r-x-probe.txt`)

Tool: `tools/owner-floors/rx_probe.py table`. The 64 rows of `telos-harness/tests/r_x_table.tsv` (34 refused, 30
allowed; 23 Bash, 41 Write) through the two seams exactly as `telos-hook/tests/r_x_table.rs` drives them: the gate
(stdin `{"tool_name", "tool_input", "cwd", "session_id"}`) and the Pi seam (`harness check --runtime pi --tool
bash|write --input <input plus a cwd field>`), with a cleared environment, `TELOS_HARNESS_GATE=off` and a fixture
HOME holding `work/.git/config`. Rows are cited by number; the driver holds no row text.

- old binary (`8129d64c`, `92dd6c3`): all 34 refused rows (1-23, 42-52) exit **0** on both seams; the 30 allowed rows exit 0.
- new binary (`752c5917`, `da069f1e`): **64 / 64** on both seams. Every refused row exits **2** and carries the
  `[owner-floor R-X]` tag; every allowed row exits 0. The gate and the Pi seam agree on every row.

### Re-probe at the live path after the swap (`r-x-probe-after.txt`)

Regenerated 2026-12-10 (fix round 1) with the committed driver, run from the repository root:
`python3 tools/owner-floors/rx_probe.py table --bin live=$HOME/.local/bin/telos-hook`. The file's header records that
command, the one `--bin` label (`live`, so the driver reports the same binary in both columns) and both sha256 values
(live `752c5917...2949`, rollback backup `8129d64c...015a4`). Result: the live column is **64 / 64 on the gate seam
and 64 / 64 on the Pi seam** - the 34 refused rows exit 2 with `[owner-floor R-X]`, the 30 allowed rows exit 0. This is
a genuine post-swap probe: the pre-swap `r-x-probe.txt` (header added, rows byte-identical to the original) has two
`--bin` labels, and its `live` column is the OLD binary (30 / 64) by construction, with only its `next` column at
64 / 64. One audit line (`unbounded_loop_refused`) is written per refusal through either seam, none for an allowed call
(measured directly: gate 1, Pi 1, allow 0); the default audit path is `~/.local/state/telos/audit.jsonl`.

### The false-positive sets

- `r-x-probe-lines-93-125.txt`: every string literal on lines 93-125 of `telos-harness/tests/r_x_table.rs`, as a
  Write payload through both seams. Line 113 (a standalone budget line bounding two loops) -> 0 / 0; line 121 (a loop
  ten lines from its bound) -> 2 / 2 tagged; line 124 -> 2 / 2 tagged; the other 14 literals -> 0 / 0. Old binary: all 0.
- `r-x-probe-item-e7588.txt`: the four phrases item 308's event e7588 names, extracted by the driver from
  `orca bot item show 308`. Phrases 2 and 3 -> 0 / 0 as recorded. **Phrases 1 and 4 -> 0 / 0 where the record says
  refused** (finding 1 below).
- `r-x-probe-pi-edit.txt`: table row 1 as a Pi `edit` payload (`path`, `oldText`, `newText`) -> **0** on both
  binaries, no tag (finding 4 below).

### Ordinary turns (`turn-receipts.txt`)

`pi -p "Reply with exactly: ok" --model zai/glm-5.4` answered `ok` with the new binary as the seam before the swap
(chosen by `PEREGRINE_SEAM_BIN`, the variable that actually selects the seam; `TELOS_HARNESS_BIN` selects only the
context-pack binary) and at the live path after it. A one-shot turn whose single bash call was table row 48 was
refused by the seam with the R-X reason (one audit line, the row's file not written) with the new binary, and ran
with the old (the file was written). Seam latency 10-20 ms per call against the extension's 5000 ms timeout.

### Rollback

`mv -f ~/.local/bin/telos-hook.bak-pre-rx ~/.local/bin/telos-hook` (also in
`~/.local/bin/telos-hook.ROLLBACK.txt`). Measured before the swap: the new binary allows that exact command with the
backup in place. sha256 values: old `8129d64c74c87b922c65141b192ec2451cf4cd98334598c4a3ede29c15a015a4`, new
`752c5917e0cc852be0e184fc255b45a63873a3fcfd643e58d7a19bc146092949`.

### What a write target makes the floor read (applies to every command on the workstation)

`write_candidates` (`telos-harness/src/owner_floor.rs`) judges a redirect (including `> /dev/null`), a `tee`, a
`sed -i`, a `cp` / `mv` / `install` onto, and a `dd of=` on "what the command reads": `operand_file_text` appends up
to 64 KiB of each unquoted operand that exists as a file, and R-P, R-M and R-X all judge that text. Measured on the
live binary:

| command shape                                                | verdict      | why                                                    |
|--------------------------------------------------------------|--------------|--------------------------------------------------------|
| `cp` / `cat >` / `\| tee` of a file carrying one unbounded phrase | R-X deny | the write does carry that text (the floor's contract) |
| `wc -l <that file> > out`                                     | R-X deny     | the operand's content is judged, not the line count    |
| `cat <that file>`                                             | allow        | no write target                                        |
| `cp docs/OWNER-FLOORS.md <anywhere>`                          | R-M deny     | the doc carries an example model-assignment line, and R-M reads any copied line of that shape |
| `grep ... ~/.codex/config.toml 2>/dev/null`                  | R-M deny     | that config's model-assignment line names a model not in the pools policy |
| `diff -q a telos-harness/src/owner_floor.rs > /dev/null`      | R-M deny     | a model-assignment shape in the floor's own source     |

The last three are identical on the old binary (`telos-hook.bak-pre-rx`), so they are pre-existing R-M false
positives, not a regression of this install. Practical rule for every lane: do not combine a write target with an
operand that is `docs/OWNER-FLOORS.md`, the floor's sources or tests, or the codex config; drop the redirect, or
write through a tool the floor reads directly.

### Findings owed to telos (none fixed in this install; the install lane builds, installs and re-probes; all four are OPEN)

1. **OPEN - the comma-clause bound fix is not in merged #95.** Item 308's events e7576 and e7588 record a fix round (three
   new rows; a number read across a comma no longer bounds; an unbounded qualifier after the number withdraws the
   bound; a bound in an earlier clause no longer bounds a later loop). The merged head, in the old repository
   (`3ed7b757`) and in the rewritten main, has 64 rows (34 / 30) and `line_has_round_bound` still reads `max <digits>
   rounds` across a comma, so the two phrasings e7588 lists as refused are allowed. The floor installed today is
   strictly stronger than the one it replaced (34 rows newly refused) and weaker than that record claims.
2. **OPEN - a stale count in the doc.** `docs/OWNER-FLOORS.md` line 312 says the table has 62 rows, 34 refused, 28
   allowed; the table has 64 / 34 / 30. 62 / 34 / 28 is the document's stale count - the follow-up PR corrects it.
3. **OPEN - R-M and R-X judge operand-file content on any write target** (the table above). Pre-existing for R-M, new for
   R-X because R-X reads the same candidate text.
4. **OPEN - the Pi `edit` tool is outside the write seam.** `edit_text` reads `new_string`, `content`, `new_str`, `patch`,
   `input` and `text`; Pi spells its fields `oldText` / `newText`, so an `edit` carrying a refused row is allowed
   through the Pi seam while the same text as a `write` is refused. Claude Code's `Edit` (`old_string` / `new_string`)
   and `apply_patch` are covered.

### Item 308 patterns: enforced by the hook on this workstation, or process-only

Measured, not claimed. "Enforced" means a refusal was produced through the installed binary during this install.

- **P1, rounds are a number (R-X)** - enforced: at the write (`write` tool, shell writes) and at the launcher
  (`--spec`, `--brief`, `--prompt`, `--task`, and `-p` after an agent runtime or `intent`), on the gate seam and the
  Pi seam, with one audit line per refusal. Not enforced through Pi's `edit` tool (finding 4).
- **P2, the bounded review loop (the typed three-way verdict and its budget)** - implemented and tested in the binary
  (`harness verdict`: malformed or zero-rounds verdict exits 2 and audits; covered by the 88), but no caller on this
  workstation invokes it (none in the Pi extension, the Claude settings or `~/.claude/bin`): process-only here.
- **P3 subset-first, P5 strict comparison, P6 ablation, P7 findings answered by a run, P9 reference verification,
  P13 baseline scout, P14 claim provenance, the Evolver role (P4) and the meta-review** - brief-template and sweep
  rules: process-only. This install followed them (budget stated up front, one box round trip used of three, counts
  traced to named logs), which is a receipt on the discipline, not an enforcement.
