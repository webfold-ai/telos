# `signals/` — detection traits

Cross-cutting classifiers used by transforms. Lives at the crate root because the same classifier feeds many transforms; nesting under `transforms/` would imply ownership by one consumer.

## Trait family

| Trait | Granularity | Status |
|---|---|---|
| `LineImportanceDetector` | one line at a time | shipped (Phase 3e.1) |
| `ContentTypeDetector` | whole blob | future generalization of `transforms::detection` |
| `ItemImportanceDetector<I>` | `&[I]` ranking | future, for SmartCrusher cells / search hits |

## Tiering — composition, not inheritance

`Tiered<dyn Trait>` chains an ordered stack. The first tier whose signal exceeds `ESCALATE_THRESHOLD` (0.7) confidence wins; lower-confidence tiers fall through. If nothing crosses the threshold, the highest-confidence signal seen is returned so the caller still gets the best guess.

Today `KeywordDetector` is the only tier registered. The tier API is the seam where future ML detectors slot in.

## How to add a new detector

1. **Confirm granularity.** A line classifier implements `LineImportanceDetector`. A blob classifier gets a new trait. Don't shoehorn cross-granularity work into one trait.
2. **Implement `score(&self, ...) -> ImportanceSignal`.** Set `confidence` honestly: 0.7+ if the detector is the right authority for this input, lower if you want the next tier to override on disagreement.
3. **No silent fallbacks.** Per project conventions, return `ImportanceSignal::neutral()` when you have no information — never fabricate a positive answer with low confidence to "fail open".
4. **Wire into `Tiered` at the consumer**, not in this module. The detector itself doesn't know about other tiers.
5. **Add parity fixtures** if the detector replaces or augments an existing one. Mark divergence lines with `// fixed_in_<phase>` markers.

## Canonical named AUTO tier

With `auto-decide`, `AutoUnitTier` consumes `autofold::label::Labeller`, not a copied engine or a bare numeric artifact. Autofold compiles a named `Rubric`; its round-robin training witnesses and retained `class_names` establish what each model class means. Telos supplies an explicit `ImportanceClass` for every trained name. Policy order and numeric class order are independent.

`AutoUnitTier::new(labeller, classes, min_confidence)` rejects missing, duplicate or unknown mappings, empty or duplicate training names, nonfinite/out-of-range priorities and invalid confidence floors. `from_labelled` is a convenience over the canonical rubric compiler and passes the caller's training/holdout configuration unchanged.

A prediction must carry the trained index/name pair and a finite probability in [0, 1]. That probability becomes the trait's confidence (f64 to f32 representation only), not a constant, a clamp or a guessed admit/reject score. Deopt, malformed predictions and below-floor probabilities return a neutral signal so `Tiered` can consult the existing keyword rules.

Enable the feature explicitly for its real consumer gates:

```sh
cargo test -p headroom-core --no-default-features --features auto-decide --lib --locked signals::auto_unit_tier::tests
cargo test -p headroom-core --no-default-features --features auto-decide --test auto_importance_consumer --locked
cargo test -p headroom-core --features auto-decide --lib --locked signals::auto_unit_tier::tests
cargo test -p headroom-core --features auto-decide --test auto_importance_consumer --locked
cargo check -p headroom-py --features auto-decide,extension-module --locked
```

The first pair isolates the minimal AUTO closure; the second retains the normal default ML features. The binding check covers downstream feature forwarding and the extension configuration, including its C build script; final wheel linking and Python import still need the existing packaging procedure. These commands require a repaired, delivered lock graph and compiler admission and have not run in this source checkpoint. The existing Python keyword API is unchanged; forwarding the feature is not a claim that a Python AUTO model interface was added.

## What does NOT live here

- Concrete transforms — they go in `crates/headroom-core/src/transforms/`.
- Static keyword data tables — they're configuration for `KeywordDetector`, not detection logic. They live alongside the detector that consumes them (`signals/keyword_detector.rs::KeywordRegistry`).
- Tag protection (`<headroom:keep>` markers) — that's user intent, not classification.
