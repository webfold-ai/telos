# Third-party dependency licences

**UNVERIFIED.** The licences of this workspace's dependencies were not collected in the 2026-11-29 audit: there is no committed
root `Cargo.lock`, the manifests include git dependencies on large repositories (`juspay/hyperswitch`, `juspay/framework-libs-rs`,
`juspay/deja`, `juspay/g2h`, `webfold-ai/{apeiron,conduit,iotadb,servelet,talon,transport}`), some of which are private, and the audit host had
too little free disk to resolve them. Run `cargo metadata` and `cargo deny check licenses` in a networked checkout and replace this file.

Known from the manifests and `vendor/SOURCES.md`:

- `telos-policy/vendor/prism`: Apache-2.0 (juspay/hyperswitch-prism); has its own `LICENSE`. Kept for design reference, not linked.
- `telos-policy/vendor/decision-engine/crates/gsm`: manifest declares Apache-2.0; the upstream repository (juspay/decision-engine) is AGPL-3.0 and ships no separate LICENSE for the crate. **Counsel review needed.**
- `telos-agent/vendor/agent_loop`: extracted from the owner's own agent loop (see `docs/LINEAGE.md`).
- Direct crates.io dependencies are declared in the member `Cargo.toml` files and were not resolved.
