# PR #61: Use the same native Tree-sitter series as the Peregrine editor

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T09:52:30Z
- Merged: 2026-12-02T09:55:36Z
- Closed: 2026-12-02T09:55:36Z
- URL: https://github.com/webfold-ai/telos/pull/61
- Head: hubert/workspace-139-tree-sitter @ 55d7ce25d95285ba2266f1bc102e8f97f94b8da9
- Base: main

## Body

Peregrine's editor and Telos both use the native Tree-sitter library. Linking the engine with the Telos workspace feature failed before compilation because the two packages selected incompatible native library versions. This change makes Telos accept the 0.26 series already used by Peregrine. The Rust grammar and indexing logic are unchanged.

All 18 native Telos workspace tests passed on the isolated builder, including the two-process conflicting write and restart cases. The Peregrine consumer has a separate build against this exact commit.

Orca item 139. Coordinator Hubert. Operately item-139-telos-native-and-HXFpvbmqVZEuoqUEdBe0fT.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
