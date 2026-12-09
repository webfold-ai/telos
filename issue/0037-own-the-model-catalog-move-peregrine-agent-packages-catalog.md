# Issue #37: Own the model catalog: move peregrine-agent/packages/catalog

- Author: yokoszn
- State: open
- Created: 2026-11-28T12:26:15Z
- URL: https://github.com/webfold-ai/telos/issues/37
- Labels: -

## Body

**Source**: `webfold-ai/peregrine-agent` @ `c4bcf388`, `packages/catalog` (`@oh-my-pi/pi-catalog`, 221 TS files).

Model catalog and capability tables — what models exist, their context limits, reasoning/vision/tool support, pricing. Model selection is a **policy input**, which is telos' job, and today every agent binary carries its own copy.

**Work**
- [ ] move the catalog data + accessor as a telos crate (Rust), since the consumers are Rust (`peregrine`, `ai-gateway`)
- [ ] keep the TS shape available until `packages/ai` moves (conduit issue) so the TS agent still builds
- [ ] peregrine deletes `packages/catalog` once `ai` no longer imports it

**Acceptance**: catalog is one artifact, versioned here; peregrine and ai-gateway read it instead of vendoring it.

## Comments (0)
