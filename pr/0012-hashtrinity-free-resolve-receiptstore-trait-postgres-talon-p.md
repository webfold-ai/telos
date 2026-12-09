# PR #12: Hashtrinity-free resolve: ReceiptStore trait (Postgres), talon, pinned transport

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-15T02:46:15Z
- Merged: 2026-11-15T06:57:19Z
- Closed: 2026-11-15T06:57:19Z
- URL: https://github.com/webfold-ai/telos/pull/12
- Head: yokoszn/hashtrinity-free-resolve @ 928cbfdf9855cc63c62c035172712103153c9e80
- Base: main

## Body

Fresh resolve: zero hashtrinity and zero memoryfold packages (cargo tree -i matches nothing). telos-receipt/client use a telos-owned ReceiptStore trait with PgReceiptStore (feature postgres) and MemoryReceiptStore (tests); iotadb not used because its room module (memoryfold/ crate) still depends on Ptyktos/sangsec (hashtrinity). Gates on head: clippy --workspace --all-targets --all-features -D warnings green; test --workspace --all-features --locked green incl. Postgres round-trip against a scratch container. Base (505e8d8) does not resolve (../../transport, gitlab memoryfold) and its vendored gsm crate lacked data/gsm.csv. Open: apeiron/wirefold/talon/modelfold/transport revs still diverge (4 apeiron revs in the lock) until the chain pin table lands.

🤖 Generated with [Claude Code](https://claude.ai/code)

https://claude.ai/code/session_01Ch6CrdfHwxs51yRG4kCpRo

## Reviews (0)

## Review comments (0)

## Issue comments (0)
