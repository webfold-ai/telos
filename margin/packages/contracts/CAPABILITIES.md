# Capability contracts (stub landing zone)

Every tool Margin can invoke is wrapped in a capability contract with the six mandatory
faces. Tool success is never verification — `verify` must check external state.

```
describe    -> name, cost model, side effects, latency class, evidence produced
quote       -> binding cost for this exact request (base + worst case), TTL
preflight   -> dry-run against live state; NO side effects; idempotency key issued
execute     -> performs the effect; returns idempotency-scoped outputs; compensable
verify      -> checks EXTERNAL state (on-chain tx, vendor invoice, analytics event),
               not the tool's own return value
compensate  -> bounded rollback; what it can and cannot undo, declared up front
```

## Registry (initial)

| capability | wraps | status |
|---|---|---|
| `web.extract_invoice` | fold `webfold`+`transcode` extraction | exists pre-event (adapter to write) |
| `web.crawl_campaign` | fold `webfold` crawl index | exists pre-event (adapter to write) |
| `memory.query` | fold `memoryfold` | exists pre-event (adapter to write) |
| `routine.compile` | fold `autofold` guard+GBM offload | exists pre-event (adapter to write) |
| `seo.keyword_research` | OpenSEO MCP | to build |
| `circle.x402.pay` | Circle agent wallet / x402 | to build |
| `arc.anchor_receipts` | receipt Merkle root anchor | to build |
| `ops.collect_receivable` | fold `opsfold` collections | to build |
