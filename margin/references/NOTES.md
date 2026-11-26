# Notes on vendored references (read-only, do not modify)

## references/OpenResearch
Upstream: alphaXiv/OpenResearch @ main (shallow clone, 2026-09-12)
Why here: the Research layer pattern — parallel research agents in isolated git worktrees,
experiment trees with lineage, run-anywhere compute. Margin uses the *pattern* via an adapter;
the brief's tool-integration rule says capability contracts, not deep forks.

## references/solvent-agent
Upstream: ianalloway/solvent-agent @ main (shallow clone, 2026-09-12)
Why here: the closest existing implementation of a P&L-gated autonomous agent loop
(margin gating before job start, Stripe test-mode, vendor screening, live P&L). Margin's
Operator layer is this concept on Arc rails with fold-native internals.
