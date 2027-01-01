# Verified workspace delivery

The native `telos_core::store::snapshot` tree remains the authority for
workspace identity. `Snapshot::descriptors()` exposes existing path, mode and
SHA-256 metadata without embedding file bodies. On Linux
`restore_verified` accepts the independently approved tree root and an
authorized content-fetch callback. It verifies the root and every body,
deduplicates fetches across paths, enforces object and logical output limits,
creates a new private directory and returns received/written bytes and object
counts. Mutable workspace files are independent copies, not hardlinks to a
shared cache. A failed restore removes its newly created directory; existing
workspaces are not overwritten.

The caller must own the destination parent exclusively, authorize all content
reads, and cap network response bodies before allocation. The transfer uses
the present SHA-256 snapshot identity; no second snapshot store or new wire
protocol was introduced. Empty directories, symlinks, ownership and sparse
layout are not captured by this tree. There is no crash-durable publication
claim or automatic Nexus/Caretaker remote transport binding.

Tested the actual snapshot and SHA-256 modules with isolated optimized Rust:
five tests passed (two new controls plus existing tree/revert and FIPS digest
tests). A 64-file identical-content fixture retrieved one 12-byte object,
wrote 64 independent files and reproduced the existing root. Wrong root,
wrong bytes, path traversal, output budget and overwrite controls fail closed.
Full workspace and live runtime tests were not run.
