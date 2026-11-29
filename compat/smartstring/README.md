# Webfold SWC string adapter

Original Webfold AI code, Apache-2.0. It uses `std::String` to supply the buffer
operations required by the resolved SWC JSX entity reader. No upstream
smartstring implementation is included.

Supported surface: `LazyCompact`, `SmartString<LazyCompact>::default()`,
`push(char)`, dereferencing to `str` (including UTF-8 slicing and prefix
queries), and `Display`. The mode is sealed. Other APIs and feature names fail
at compilation or Cargo resolution; a build without `std` is rejected.

The buffer uses heap storage and may allocate where the upstream implementation
used inline storage. Allocation/performance parity is not claimed. Policy
evaluation, budgets, Cedar authorization and signed evidence are unchanged.

Cargo applies patches from the consuming workspace root. A consumer of telos
through Git must select this package in its own `[patch.crates-io]` table at
the same checked telos revision; a dependency's patch table is not inherited.
Verify the consumer's resolved normal/build and all-feature graphs before
treating that consumer's licence finding as cleared.
