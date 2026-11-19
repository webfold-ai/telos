import Lake
open Lake DSL

require aeneas from "../../../aeneas/backends/lean"

package «intent-evaluation-proof» where

@[default_target]
lean_lib IntentEvaluation where
  roots := #[`IntentEvaluation]
