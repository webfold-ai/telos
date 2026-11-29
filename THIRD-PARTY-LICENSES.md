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

## Scoped policy string-buffer repair

The `telos-policy` dependency graph now resolves the package name `smartstring`
to original Webfold code in `compat/smartstring` (Apache-2.0), selected by the
workspace-root patch. The upstream smartstring implementation is absent from
that resolved graph. This adapter supplies SWC's JSX entity buffer API using
`std::String`; see its README and licence file for provenance and scope.
Consumers through Git must select the adapter at their own workspace root.
This scoped dependency repair does not establish clearance for the other
workspace members or the vendored source listed above.
