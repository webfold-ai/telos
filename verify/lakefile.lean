import Lake
open Lake DSL

-- Telos's policy-engine combinators (Cedar, OPA, GoRules/JDM), modeled directly on song's own
-- Term/state universal fold rather than as independently-invented Rust proved via Charon/Aeneas
-- (that path hit a real, repeated memory wall on the build host -- see PolicyCombinators.lean's
-- own header for why this path was chosen instead). No Mathlib: song itself has none, and none of
-- these proofs need it -- structural induction over List/Term is enough, same as formance-verify.
package «telos-verify»

-- No external packages: the Term/state/spine fold the proofs stand on is vendored at
-- TelosVerify/Foundation.lean (the upstream song repo was retired and its history removed).

@[default_target]
lean_lib TelosVerify where
  globs := #[.submodules `TelosVerify]
