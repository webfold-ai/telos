# peregrine-tui

A read-only terminal view over telos' **decision stream**: what the policy gate
allowed or denied, and why.

```
peregrine-tui <receipts.jsonl> [--limit N] [--no-follow] [--dump]
```

## Where the stream comes from

The stream is the log `telos-gate` writes. Not a new one, and not a copy.

| Step | Source of record |
| --- | --- |
| the gate decides, builds a receipt, appends it **before** answering | `telos-gate-core/src/service.rs`, `GateService::gate` (`self.store.append(&document)`) |
| the append is one JSON document per line, `write_all` + `sync_data`, mode 0600 | `telos-gate-core/src/receipt_log.rs`, `FileReceiptLog` / `ReceiptStore::append` |
| the document is a `telos_receipt::DecisionReceipt` | `telos-gate/src/main.rs`, `TelosDecider::receipt` |
| the file is chosen by the gate's `--receipts` flag | `telos-gate-core/src/cli.rs` |

The receipt carries everything on screen:

- `cedar_decision.decision` — `ALLOW` / `DENY`, shown as the verdict
- `outputs.reason` and `outputs.layer` — **why**, and which engine said so
- `state_observed` — `tool`, `side_effect`, `integration`, `caller`, redacted `args_summary`
- `rule_versions` and `cedar_decision.determining_policies` — the policy bundles the decision was made under
- `cedar_decision.request_digest` and `canonical_hash` — the receipt's own identity

This crate takes that shape from `telos-receipt` by git dependency rather than
re-declaring it, so a receipt the gate writes is a receipt this view can read.

## What it deliberately is not

- **Not a policy engine.** It evaluates nothing and does not re-derive a
  decision. `ALLOW`/`DENY`/anything else is printed as the receipt recorded it;
  a verdict word it has never seen is shown verbatim rather than coerced.
- **Not a second source of truth.** It holds no durable state and writes
  nothing. The bounded in-memory window is a view of the file, and the header
  says how many older receipts fell off it.
- **Not a writer.** The log is opened for reading only; a test asserts the file
  bytes are identical before and after a read (`tests/log.rs`).
- **Not lossy.** A line it cannot parse as a `DecisionReceipt` is shown as
  *unreadable*, with the parse error, and counted in the header. The log stores
  its body verbatim and carries no receipt type of its own, so another decider
  (margin, for instance) can write documents this crate does not know; skipping
  them silently would report a clean stream over a policy blind spot.

The dependency arrow is one-way: `peregrine-agent -> telos`. Nothing in `telos`
depends on this crate, and no such dependency may be added.

## Keys

| Key | Action |
| --- | --- |
| `q` | quit |
| `↑` `↓` / `k` `j` | move the selection (moving up stops following) |
| `PgUp` `PgDn` | move ten rows |
| `g` `G` | first / last |
| `/` | search tool, caller, integration, layer, reason or args (`Enter` keep, `Esc` cancel) |
| `a` `d` `0` | show only allows / only denials / everything |
| `f` | follow the tail, or pause |
| `Esc` | clear the search and the filter |

`--dump` prints the same columns as text and exits; it is automatic when stdout
is not a terminal, so `peregrine-tui log.jsonl | tail` works.

## Following the file

The log is append-only, so following is a byte offset rather than a watcher:
each poll compares the file length with the bytes already read (`src/feed.rs`).
Three cases are handled and tested:

- **the gate has not started** — the path does not exist, the view says
  `WAITING` and keeps polling, so opening the view first is a valid workflow;
- **a partial trailing line** — held back until its newline lands, because half
  a decision rendered as a decision is worse than one poll's delay;
- **the file shrank** — the stream on disk is not the one being read, so the
  view reloads instead of reading past the end.

Known limit: a rotation that leaves a file of the *same or greater* length at the
path is not detected, because the offset is the only identity carried. In
practice `telos-gate` keeps its `File` open, so a rotation leaves a fresh, empty
file at the path and the reload fires.

## Sanitization

A receipt's reason is the decision engine's own text and its `args_summary` is
caller-supplied; both can carry control bytes (`telos-gate-core`'s own test
decider produces `"cedar policy denies\u{7}"`). Every string is passed through
`ui::sanitize` before rendering: newline, carriage return and tab become a
space, any other control byte becomes `·`. A test renders a log containing those
bytes and asserts none reach the terminal.

## Tests

```
cargo test -p peregrine-tui
```

`tests/fixtures/receipts.jsonl` is four `telos_receipt::DecisionReceipt` values
serialized with the crate's own `Serialize` and the field set the gate fills —
not hand-written JSON. If a future telos rev renames or retypes a field the gate
writes, the parse in `tests/log.rs` fails here instead of in an operator's
terminal.
