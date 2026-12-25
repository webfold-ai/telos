# Zoetrope vendoring note

This directory is a source vendoring of `furkankly/zoetrope` for Syndesi.

- Upstream: https://github.com/furkankly/zoetrope
- Imported commit: `077707da679955c0402c39ca992bf56cdc6b0264`
- License: MIT (see `LICENSE`)

The Rust crate remains intact, including the portable model, timeline, graph
projection, defensive transcript parser, native tailer, terminal frontend, and
WASM frontend source. Syndesi depends on it with default features disabled and
adapts Codex and OpenCode records into the same `SessionModel`/`Timeline` data
path used by Claude Code.
