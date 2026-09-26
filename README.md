# telos

TeloS — **shared agent completion-loop governance**. The agent stack's
gate that decides whether a claim becomes a marked-done event.

## What it is

TeloS sits between any Ptyktos agent (ptyktos-coding-agent, ptyktos-api,
any third-party agent talking to Ptyktos primitives) and the marker layer
that records `done`. Before `done`, the claim must pass through TeloS:

1. The agent calls `telos gate <tool> <payload>`.
2. TeloS evaluates the claim against the embedded policy bundle
   (Cedar-stub by default; cedar-eval or zeno-jdm behind feature flags).
3. TeloS emits an `AuthorizerVerdict` to the audit log (§3.2).
4. Only `allow` verdicts unlock the `done` event.

TeloS is the missing piece between "agent says it's done" and "agent is
allowed to mark it done". Without TeloS, every agent has the same trust
level as the operator — fine for the operator's own sessions, ruinous for
multi-tenant fleets.

## What lives here

| Surface | Path |
|---|---|
| Library `telos` | `src/` |
| `telos-client` | a small CLI wrapper for agent runs |
| `telos-injection` | sandbox / mock for tests |
| `telos-policy` | embedded policy bundles |

## Build

```sh
cargo build --release
```

## See also

- [`Ptyktos/ptyktos-coding-agent`](https://github.com/Ptyktos/ptyktos-coding-agent) —
  calls `telos gate` on every tool invocation
- [`Ptyktos/sangsec`](https://github.com/Ptyktos/sangsec) — provides the
  decision-receipt format `telos` validates against

## License

SPDX: `MIT OR Apache-2.0`. Ptyktos substrate.
