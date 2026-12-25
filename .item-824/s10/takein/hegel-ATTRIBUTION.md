# Attribution: Hegel

This repository is our take-in of **Hegel**, a property-based testing engine
built on Hypothesis.

- Upstream: https://github.com/hegeldev/hegel
- Our repository: https://github.com/webfold-ai/hegel
- Upstream commit taken: `2f01300bf17f61577198ed344ab41c5f0d58da97`
- Licence: **MIT** (SPDX `MIT`), checked at `LICENSE` in this repository and via
  `gh api repos/hegeldev/hegel/license` (spdx_id `MIT`).
- Copyright: the Hegel authors, retained in `LICENSE`.
- What we did: forked the repository under our organisation, unmodified. The
  fork carries this attribution file; the code is upstream's. We consume the
  Rust frontend, the `hegeltest` crate (0.54.9), from crates.io.
- Why: item 824 S10 uses Hegel for the property-based tests over the real
  harness seam (`telos-hook/tests/item_824_s10_properties.rs` in
  `webfold-ai/telos`).

No upstream code was copied into an existing repository: the take-in is its own
repository, and the licence and copyright travel with it.
