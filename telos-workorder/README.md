# Telos WorkOrder contracts

`telos-workorder` keeps the existing Telos import path and reexports the canonical
`workfold::workorder` API from the released `workorder-types` tag `v0.2.0`.
The original implementation and its unit tests now live in that shared crate;
Telos retains its research-admission and tool-audit integration regressions.

The default `native` feature retains UUID generation, process clock and native
helpers. Portable consumers use `default-features = false` and supply identity
and time to `WorkOrder::new_at` and `SourceManifest::record_at`. This contract
package does not authorize tools, issue verified receipts or perform execution.
Telos and Nexus remain responsible for those application services.

This package has its own workspace and lockfile, so its portability checks do
not compile the native Telos process, shell, filesystem or database graph.

```sh
cargo test --manifest-path telos-workorder/Cargo.toml --locked
cargo test --manifest-path telos-workorder/Cargo.toml --locked --no-default-features
cargo check --manifest-path telos-workorder/Cargo.toml --locked \
  --no-default-features --target wasm32-unknown-unknown
```
