# telos-verify — the Lean proofs, now inside telos

Moved from `webfold-ai/telos-verify` (commit `a205303d473e19dc3f607931c1e8be97e3982a19`) so the proofs of the policy combinators live
beside the code they prove. `TelosVerify/Foundation.lean` is the shared algebra,
`PolicyCombinators.lean` the Cedar/OPA/GoRules combinators, `Numscript.lean` the numeric script.

Build: `cd verify && lake build`. The toolchain is pinned in `lean-toolchain`.
