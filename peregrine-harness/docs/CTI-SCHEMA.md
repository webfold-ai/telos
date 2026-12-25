# CTI Schema — derivation, field-level citations

The canonical CTI (Cyber Threat Intelligence) schema lives at
`domain-ontologies/src/cti.rs` (Peregrine substrate). This document is the field-level
**citation** source — every field below traces back to one of the curated sources in
`github.com/curated-intel/CTI-fundamentals` (vendored at
`security/external/cti-fundamentals` for offline reference).

## Standards this catalogue derives from

| Standard | URL / entry | What it gives us |
|---|---|---|
| **Diamond Model** | CTI-fundamentals: `Archive/diamond.pdf` (Caltagirone, Pendergast, Frigault) | The four facets of intrusion: adversary / capability / infrastructure / victim |
| **MITRE ATT&CK** | `attack.mitre.org` | Technique IDs (`T1486`), tactics (14), platforms |
| **VERIS** | CTI-fundamentals: "VERIS framework" (Verizon DBIR) | A4 taxonomy: Actor / Action / Asset / Attribute |
| **Cyber Kill Chain** | CTI-fundamentals: `Cyber_Kill_Chain.pdf` (Lockheed Martin) | Seven-stage kill chain (Recon → WoP → Delivery → Exploitation → Installation → C2 → Actions) |
| **Unified Kill Chain** | `unifiedkillchain.com` (Paul Pols) | ATT&CK + Cyber Kill Chain + UC fusion |
| **Pyramid of Pain** | CTI-fundamentals: `the-pyramid-of-pain.html` (David Bianco) | Indicator type difficulty-to-change ordering |
| **TLP v2** | FIRST.org Traffic Light Protocol | RED / AMBER / AMBER+STRICT / GREEN markings |
| **Mandiant APT1** | CTI-fundamentals: `mandiant-apt1-report.pdf` | Attribution-evidence precedent |
| **BushidoUK Threat Group Naming** | CTI-fundamentals: "Threat Group Naming Schemes" | Alias conventions |
| **CrowdStrike Adversary Ranking** | CTI-fundamentals: "first-ever-adversary-ranking" | Sophistication tiers (minimal → strategic) |
| **Mandiant Targeted Attack Lifecycle** | CTI-fundamentals: Mandiant | Campaign objective + motivation |
| **Google Project Zero "0days In the Wild"** | CTI-fundamentals: GP0 sheet | Exploit availability tiers |
| **MITRE ATT&CK Mitigations** | `attack.mitre.org` | M-ids (`M1047` for Audit) |

## Object types and field derivations

### `cti.threat_actor` — Diamond Model §adversary + BushidoUK

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `name` | String | CTI-fundamentals: "Threat Group Naming Schemes" (BushidoUK) |
| `kind` | enum | Diamond Model §adversary taxonomy + CTI-fundamentals Mandiant APT1 |
| `aliases` | String[] | CTI-fundamentals: "Threat Actor Profile Guide" |
| `sponsors` | String[] | Mandiant APT1 attribution-evidence precedent |
| `motivation` | enum | Mandiant Targeted Attack Lifecycle §motivation |
| `sophistication` | enum | CTI-fundamentals: CrowdStrike adversary ranking |
| `first_seen` | Date | per-object convention |
| `last_seen` | Date | per-object convention |
| `ttp_refs` | String[] | MITRE ATT&CK technique IDs (Mandiant + MSTIC reporting shape) |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.campaign` — Mandiant lifecycle + Lockheed CKC

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `name` | String | per-object convention |
| `objective` | Text | Mandiant Targeted Attack Lifecycle |
| `first_seen` / `last_seen` | Date | per-object convention |
| `phase` | enum | Lockheed Cyber Kill Chain (7 stages) |
| `phase_sequence` | String[] | Unified Kill Chain (Paul Pols) — when spanning ATT&CK + CKC + UC |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.indicator` — Pyramid of Pain (David Bianco)

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `type` | enum | Pyramid of Pain-ordered (hashes → TTP) |
| `value` | String | the indicator value |
| `confidence` | enum | analyst convention |
| `first_seen` / `last_seen` | Date | per-object convention |
| `expires_at` | Date | DHS AIS / FIRST.org convention |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.attack_pattern` — MITRE ATT&CK

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `mitre_attack_id` | String | ATT&CK technique ID (e.g. `T1486`) |
| `name` | String | ATT&CK technique name |
| `tactic` | enum | ATT&CK tactic (14 Enterprise tactics) |
| `platforms` | enum[] | ATT&CK platform enum |
| `description` | Text | MITRE catalog copy |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.vulnerability` — CVE / NVD / CISA KEV

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `cve_id` | String | CVE ID (canonical alias) |
| `cvss_v3` / `cvss_v4` | Number | CVSS base score |
| `epss_score` | Number | FIRST.org EPSS exploitation probability |
| `kev_listed` | Boolean | CISA KEV catalog |
| `published_at` | Date | CVE published date |
| `summary` | Text | NVD summary |
| `affected_products` | String[] | CPE 2.3 identifiers |
| `cwe` | String | CWE ID |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.exploit` — Google Project Zero "0days In the Wild"

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `availability` | enum | CTI-fundamentals: GP0 0days-in-the-wild tiering |
| `source` | enum | exploit source (github / exploit-db / metasploit / packet-storm / vendor / manual / unknown) |
| `url` | URL | the public exploit URL — REDACT BEFORE EXPORT |
| `first_seen` | Date | per-object convention |
| `mature` | Boolean | weaponized status |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.mitigation` — MITRE ATT&CK Mitigations

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `mitre_mitigation_id` | String | ATT&CK M-id (e.g. `M1047` for Audit) |
| `name` | String | display name |
| `description` | Text | MITRE catalog copy |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

### `cti.threat_advisory` — NVD / GHSA / vendor PSIRT / CISA KEV / OSV

| Field | Type | Source |
|---|---|---|
| `id` | String | local primary key |
| `source` | enum | advisory source |
| `source_id` | String | upstream identifier (`GHSA-xxxx-yyyy` / `CVE-...` / vendor ID) |
| `url` | URL | canonical advisory URL |
| `title` | String | advisory title |
| `summary` | Text | plain-language summary |
| `published_at` | Date | published date |
| `last_modified` | Date | last modified date |
| `veris.actor` | enum | VERIS A4 actor |
| `veris.action` | enum | VERIS A4 action |
| `policy.tlp` | TLP | FIRST.org TLP v2 |

## Link types

| Link | From → To | Source |
|---|---|---|
| `cti.lt.actor_uses_ttp` | threat_actor → attack_pattern | per Diamond Model |
| `cti.lt.actor_operates_campaign` | threat_actor → campaign | Mandiant Targeted Attack Lifecycle |
| `cti.lt.campaign_targets_vulnerability` | campaign → vulnerability | Mandiant lifecycle |
| `cti.lt.campaign_uses_indicator` | campaign → indicator | per-object convention |
| `cti.lt.indicator_observed_in_campaign` | indicator → campaign | per-object convention |
| `cti.lt.vulnerability_exploited_by` | vulnerability → exploit | GP0 0days-in-the-wild |
| `cti.lt.vulnerability_mitigated_by` | vulnerability → mitigation | MITRE Mitigations |
| `cti.lt.attack_pattern_mitigated_by` | attack_pattern → mitigation | MITRE Mitigations |
| `cti.lt.advisory_references_vulnerability` | threat_advisory → vulnerability | NVD / GHSA / vendor PSIRT |

## Standards projections

| Standard | How this catalogue projects |
|---|---|
| **STIX 2.1** | Every object type has a natural STIX projection (e.g. `cti.wallet_ioc`-equivalent: `STIX Indicator` with `pattern_type: "stix"`). `talon::stix::findings_to_stix` is the bridge. |
| **MISP** | Object types map to MISP object templates (`cti.indicator` → MISP `btc-wallet` / `xmr-wallet` / etc.). |
| **MITRE ATT&CK** | `cti.attack_pattern.mitre_attack_id` carries the T-id; `cti.mitigation.mitre_mitigation_id` carries the M-id. |

## What's intentionally NOT in this catalogue

- **TLP-RED indicators' plaintext values** in cross-tier exports — `talon::redact` enforces
  the gate per `darkweb.rs::REDACT_BEFORE_EXPORT`.
- **Exploit URLs as raw URLs** — same provenance.
- **Bulk actor export** — the schema is row-shaped; bulk export is talon + defectdojo's job,
  not this catalogue.

## v0 → v1 schema location

This catalogue is canonical in `domain-ontologies::cti`, which builds and whose tests pass.
It is not in `biota-app` yet: that crate's `src/ontology/` is a merge of two incompatible
schema lineages (foundry `Ontology` vs `iotadb::Lorelake`) and does not compile as it stands.
See `biota/app/docs/ONTOLOGY-LINEAGE-SPLIT.md`. Nothing about the CTI shape depends on how
that is resolved.

## Cross-references

- [`docs/VULN-HARNESS.md`](./VULN-HARNESS.md) — the harness architecture.
- `domain-ontologies/src/cti.rs` — the canonical Rust catalogue.
- `security/external/cti-fundamentals/README.md` — the curated source list (vendored).