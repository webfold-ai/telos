import Lake
open Lake DSL

-- The proof repo depends on the *local* Aeneas Lean backend, pinned by the
-- revision recorded in `proof/README.md` and `proof/register.toml` of the code
-- repo.
--
-- 2026-09-30 (origin/main reconciliation): origin had pointed this at a Ptyktos
-- aeneas fork (`../../ptyktos-aeneas/ptyktos-aeneas/backends/lean`) carrying an
-- `AENEAS_BATTERIES_REV` override for a broken upstream batteries pin. That fork
-- is not present on this machine, and `../../aeneas` @ `557f7a15` builds
-- `IntentProofs` green (1711 jobs, Lean `v4.31.0`). Kept on upstream; a machine
-- that has the fork can point this line at it locally (or symlink
-- `../../aeneas`).
require aeneas from "../../aeneas/backends/lean"

package «intent-proofs» where

@[default_target]
lean_lib «IntentProofs» {}
