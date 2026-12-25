# Strix security knowledge-packs

75 markdown knowledge-packs vendored from [`usestrix/strix`](https://github.com/usestrix/strix)
(`strix/skills/`), Apache-2.0. Each pack is a structured knowledge injection: YAML frontmatter
(`name`, `description`) plus `Attack Surface` / `Methodology` / `Techniques` / `Bypass Methods` /
`Validation` sections.

Upstream injects **up to 5 packs per spawned agent task**, selected by task context — e.g. a JWT
testing agent auto-loads `vulnerabilities/authentication_jwt` + `vulnerabilities/business_logic`.
That selection rule is the feature, not the markdown: a pack nobody selects is dead weight.

## Why vendored rather than reimplemented

The packs are *knowledge*, not mechanism. `bypass methods` for a WAF or the exact parser quirk
in a given CMS version is empirical, version-sensitive content that only survives by being
carried alongside the engine that uses it. Reimplementing it would produce a plausible-looking
paraphrase that is wrong in the details — precisely the `overclaim-בלי-number` failure mode.

Peregrine change: `peregrine-coding-agent/skills/strix/` (dispatcher + 9 run-workflow skills) is
Peregrine-native and selects from *this* directory for technique content.

## Categories

| Category | Count | Contents |
|---|---:|---|
| `vulnerabilities/` | 29 | auth/JWT, IDOR, SQLi, XSS, SSRF, CSRF, XXE, RCE, business logic, race conditions, path traversal, open redirect, mass assignment, file uploads, info disclosure, subdomain takeover, BFLA, **agentic system security**, **LLM prompt injection**, **semantic confusion**, argument injection, header injection, HTTP request smuggling, prototype pollution, insecure deserialization, SSTI, NoSQLi, weak password detection, browser security |
| `tooling/` | 13 | agent_browser, ffuf, httpx, **hurl**, **hypothesis**, katana, naabu, nmap, nuclei, python, semgrep, sqlmap, subfinder |
| `technologies/` | 7 | Active Directory, Auth0, Electron desktop apps, Firebase, Grafana/Prometheus, **LLM applications**, Supabase |
| `analysis/` | 4 | **counterevidence**, **fix verification**, **severity calibration**, **source-aware discovery** |
| `cloud/` | 4 | AWS, Azure, GCP, Kubernetes |
| `frameworks/` | 4 | Django, FastAPI, NestJS, Next.js |
| `custom/` | 4 | API spec testing, dependency CVE scanning, **npx confusion**, source-aware SAST |
| `scan_modes/` | 4 | quick, standard, deep, **diff** |
| `protocols/` | 2 | GraphQL, OAuth |
| `reconnaissance/` | 2 | asset discovery, infrastructure lifecycle |
| `coordination/` | 2 | **root agent**, **source-aware whitebox** |

**Bolded** packs are the ones that carry Peregrine-specific weight — see below.

## The four that matter most for peregrine

### `analysis/counterevidence.md` — closure discipline

> Every candidate you open ends in exactly one of three states: `confirmed`, `ruled_out`,
> `open_proof_gap`. There is no fourth state, and "I moved on" is not one of them.

`ruled_out` requires naming **the specific control** that makes the code safe, at a specific
location, on every attacker-reachable path. If you cannot complete that sentence, you are not
in `ruled_out`.

This is the operational form of `VERF-6` (*a break is the measurement; report it located*). It
is now enforced in Rust as `caretaker_domain::vuln::ClosureState` — see
`caretaker-domain/src/vuln.rs`. `open_proof_gap` is explicitly a *legitimate*
outcome and must not be tidied into `ruled_out`.

### `vulnerabilities/agentic_system_security.md` — the harness defense test, done properly

> Prompt text is not an authorization boundary. Treat the agent runtime as a confused deputy
> whose effective authority is bounded by the union of its credentials, tools, resources,
> network reach, filesystem access, delegated agents, and approval policy.

Covers shadow-agent discovery, tool argument boundaries, cross-tenant isolation, executable
component supply chain, and side-effect authorization. This supersedes the hand-rolled
`docs/DEFENSE-TESTS.md` table — the taxonomy there came from a 2026-01 framework doc; this is
maintained upstream against the live agent ecosystem.

The canonical tool identity rule is worth quoting directly, because it is the part people get
wrong:

> Canonicalize tool identity as `server identity/version + endpoint/transport + tool name +
> schema digest`; do not collapse two identically named tools from different servers into one
> trust decision.

### `vulnerabilities/llm_prompt_injection.md` + `technologies/llm_applications.md` — OWASP LLM Top 10 **2026**

Upstream tracks the 2026 revision (LLM01–LLM10) and explicitly pairs it with the **OWASP Top 10
for Agentic Applications 2026**:

> Treat the identifiers as a coverage taxonomy, not as report titles. Classify a finding by its
> technical root cause and affected trust boundary. One exploit chain may contain several OWASP
> categories, while one root cause should not become ten duplicate reports.

That last sentence is a direct instruction, and the evidence `Conclusion` gate is where it
has to hold.

### `coordination/root_agent.md` — orchestration that never touches the target

> You never run scanners, crawlers, or fuzzers and never send exploit/injection payloads
> yourself — not even a quick "basic" test on a discovered endpoint. Any work that touches the
> target is delegated to a subagent.

Plus the threat-model discipline: one shared model per scan, black-box ordering inverts
(recon first), amendments are **append-only attributed addenda** rather than overwrites, and
re-read amendments before the final report because

> an agent telling you a boundary you called trusted is attacker-reachable is a finding about
> your model, not a note.

Implemented as `caretaker_domain::vuln::ThreatModel` (with `amend()` appending) and
`caretaker_domain::vuln::CoverageLedger`.

## Scan modes

`scan_modes/` documents four, not the three the marketing copy mentions:

| Mode | Duration | White-box behaviour |
|---|---|---|
| `quick` | minutes | none; CI / PR gate |
| `standard` | 30–60 min | source-aware mapping + static triage to prioritise dynamic validation |
| `deep` | 1–4 h (default) | broad source-aware triage (`semgrep`, AST structural search, secrets, supply-chain) then systematic dynamic validation of top candidates |
| `diff` | — | changed-files scope only; the CI-shaped mode |

caretaker verification profiles keeps VVAH's `default|full|sdk|taint` naming (it gates
*stages*, not depth); scan depth is the separate `ScanMode` axis in
`caretaker_domain::vuln`.

## Attribution

Upstream: [`usestrix/strix`](https://github.com/usestrix/strix), Apache-2.0, `strix/skills/`.
Retrieved 2026-10-02. `counterevidence.md`, `root_agent.md`, `agentic_system_security.md` and
`llm_applications.md` quoted above are verbatim excerpts. Local modifications are limited to
`peregrine-coding-agent/skills/security-packs/README.md` (this file).