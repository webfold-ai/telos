# Evaluate requirement evidence

Build with `cargo build -p telos-harness --bin telos-requirements`. In a trusted verification job run

    telos-requirements WORKSPACE TARGET_SHA256 BASELINE BASELINE_SHA256 RESULTS ARTIFACT_DIR

Pin the approved baseline digest outside the candidate. Derive the target digest independently from an immutable manifest of the build, policy and runner revisions, configuration, fixtures and any model or dataset inputs. Keep all inputs in a workspace-specific read-only snapshot. An untrusted author who supplies their own pins or results can fabricate success. This CLI performs integrity and freshness checks. It neither authenticates producers nor grants runtime authority.

Use UTF-8 TSV with LF endings. The baseline starts with requirements-v1 and workspace on one line separated by a tab. Each following row is

    id version accepted_sha256 dependency_binding_sha256 engine case expected ttl_seconds since_epoch

The binding covers the decision and transitive dependencies. Since is their latest approval time. Supply one result per required ID and case, without a header.

    workspace target_sha256 id binding_sha256 engine case observed_epoch status actual artifact_sha256

For each result store a file named by the lowercase SHA-256 of its bytes. Its bytes are the first nine tab-separated fields, LF, then nonempty sanitised runner output. Use positive Unix seconds. Only status ok means the runner completed. A policy denial is an observed outcome. A timeout, undefined decision, invalid policy or evaluation error must never be translated to a successful denial.

Output lists verdict, requirement, case and artifact. Exit 0 requires complete passing evidence, 1 identifies gaps or regressions, 2 rejects malformed or unverifiable inputs. Treat every nonzero exit as blocking. An empty suite cannot pass. Retain prior snapshots for audit. Do not mix old and new attempts in one file.

## Runner responsibilities

| Producer | Observation and control |
|---|---|
| Cedar | Evaluate principal, action, resource and context with the intended schema and entity set. Exercise permit and forbid and reject diagnostics. |
| GoRules ZEN | Pin the decision graph and inputs. Check boundary values, overlapping rules and missing inputs. |
| OPA | Pin the bundle, data and query. Compare the typed result with the expected outcome and distinguish undefined. |
| Numscript | Use an isolated ledger. Check exact asset, scale, postings, conservation and repeated request behavior. Never post to a live ledger in a regression run. |
| Scenario runner | Exercise the managed operation and inspect side effects, including absence of writes on refusal. Record the trace reference. |
| Review or experiment | Resolve the authorised, scoped decision or frozen experiment within the same workspace. Record the result against the declared threshold. |

Engine names are labels. These adapters are contracts for trusted producers, not implementations in this reader. Never execute a command supplied in a requirement. A passing policy unit test does not establish application behavior, regulatory compliance or deployment.
