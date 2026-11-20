# Configuration UX of the incumbent harnesses — study

Status: **evidence — not normative**. Study documents are evidence, not requirements; this file
MUST NOT be cited as a requirement (`docs/RFC-KEYWORDS.md` §4). It feeds `docs/DIRECTION.md`
(concept E; general Log + Settings) and the W30 design `design/settings-design.md`.

Method: read-only inspection of the operator's live config trees and of the local harness
checkouts on 2026-09-25, plus the official docs cited inline. Secret files were read for
*structure only* (`jq keys`/value types); no secret value is reproduced anywhere in this study
or its siblings. `observed on this machine` means the file was read here; `from docs` means the
behaviour is documented but not reproduced locally.

## 1. What was inspected

| Harness | Version | Local evidence | Docs |
|---|---|---|---|
| OpenCode | `opencode v2.0.14`; checkout v1 `~/Workspace/opencode` @ `7c2199d` (2026-09-05), v2 `~/Workspace/opencode-v2` @ `0846214` (2026-09-22) | `~/.config/opencode/` (`opencode.jsonc`, `cli.json`, `tui.json`, `service.json`, `agent/*.md`, `agent.bak/`, `node_modules`), `~/.local/share/opencode/auth.json` (structure) | [opencode.ai/docs/config](https://opencode.ai/docs/config/) and [opencode.ai/v2/docs/config](https://opencode.ai/v2/docs/config), fetched 2026-09-25; issues [#7483](https://github.com/anomalyco/opencode/issues/7483), [#6145](https://github.com/anomalyco/opencode/issues/6145) |
| Claude Code | `2.1.281`; unofficial mirror `~/Workspace/claude-code` @ `eec3692` (2026-08-30) | `~/.claude/settings.json`, `settings.json.bak`, `~/.claude.json` (structure), `.claude/.credentials.json` (structure), `.claude/plugins/installed_plugins.json`, `known_marketplaces.json` | [code.claude.com/docs/en/settings](https://code.claude.com/docs/en/settings), fetched 2026-09-25 |
| Codex (adjacent) | `codex-cli 0.156.1` | `~/.codex/config.toml`, `auth.json` (structure), `version.json`, `rules/`, `skills/`; source `codex-rs/config/src/{config_layer_source,strict_config,diagnostics}.rs` | codex study `docs/study/codex.md`; source read at `1f17a0a` (2026-09-25) |

Adjacent prior evidence: `docs/study/opencode.md`, `docs/study/omp-claude-code-usage.md`,
`docs/study/codex.md`, `docs/study/codex-usage.md`, `docs/study/hermes-openclaw-usage.md`,
`docs/study/operator-usage.md` (+ `docs/study/operator-usage-baseline.json`), and Intent's own
`telos-core/src/config.rs`.

**Not verified.** I did not launch any incumbent TUI/`/config` menu: GUI behaviour is from docs.
I did not run `opencode debug config`. Whether OpenCode v2.0.14 still accepts the v1-shaped keys
found on disk (see §2.1) is unverified; the machine files were read, not executed. Codex's own
docs were not fetched; the Codex row is source-inspection only.

## 2. Inventory

### 2.1 OpenCode — `observed on this machine` + `from docs`

`observed`: five config-bearing files in one directory, three formats and two spellings of the
same concept:

| File | Format | Keys observed |
|---|---|---|
| `~/.config/opencode/opencode.jsonc` | JSONC | `$schema`, `provider` (v1 spelling), `plugin` (singular), `mcp` (v1 flat shape) |
| `~/.config/opencode/cli.json` | JSON | `$schema` (`/v2/cli.json`), `plugins` (plural), `diffs`, `session`, `animations` |
| `~/.config/opencode/tui.json` | JSON | `plugin` (singular) |
| `~/.config/opencode/service.json` | JSON | a `password` key holding a plaintext generated secret, mode `0600` (value not reproduced) |
| `~/.config/opencode/agent/*.md` | Markdown + YAML frontmatter | 9 agent files (`model`, `permission`, `temperature`, `steps`); 4 renamed `*.disabled` |

Also `observed`: `agent.bak/` (8 older agent files) sits beside `agent/`, so a file-based
discovery surface has a shadow copy; `node_modules/@opencode-ai/plugin@1.17.9` and
`package.json` are config-adjacent state; `~/.local/share/opencode/auth.json` holds five
provider entries shaped `{key, type}` (structure only). No project `opencode.json(c)` or
`.opencode/` directory was found under `~/Workspace` (search to depth 5); this operator uses
global config only, consistent with the set-and-forget model evidence in
`docs/study/operator-usage.md` §2.

`from docs` [opencode.ai/v2/docs/config] and [opencode.ai/docs/config]:

- Format: JSON **and** JSONC (comments, trailing commas). `$schema` gives editor validation.
- Layers and precedence, v2 (later overrides earlier): global `~/.config/opencode/opencode.json(c)`
  → ancestor `opencode.json(c)` files (farthest→closest) → `.opencode/opencode.json(c)` files
  (**every** `.opencode` config overrides **every** direct config) → session flags.
- v1 additionally documents remote `.well-known/opencode`, `OPENCODE_CONFIG`,
  `OPENCODE_CONFIG_DIR`, `OPENCODE_CONFIG_CONTENT`, system managed files, macOS MDM — eight
  tiers with their own ordering rules.
- `.opencode/` and `~/.config/opencode/` subdirectories are plural (`agents/`, `commands/`,
  `plugins/`, …); **singular names (`agent/`) are also supported for backwards compatibility** —
  which is why the machine's `agent/` still works.
- Unknown keys: issue [#7483] reports `ConfigInvalidError` on unrecognized keys; [#6145] is the
  open discussion "make config tolerant of unknown keys for forward compatibility". So the
  behaviour is strict-but-contested and version-dependent.
- Accepted-but-inert keys: v2 docs say `instructions` "does not load its entries";
  `share` and `username` are "accepted but not supported/displayed yet"; `update` at project
  level is ignored. These are silent no-ops.
- Variable substitution `{env:NAME}` (unset env → empty string) and `{file:path}` exist, so
  secrets *can* be referenced, but `apiKey` may also be written literally into config.
- v1→v2 renamed keys (`plugin`→`plugins`, `permission`→`permissions`, `provider`→`providers`,
  `mcp`→`mcp.servers`); the study `docs/study/opencode.md` §6 notes "v1→v2 rename breaks old
  configs". The machine file is v1-shaped while the binary is v2.0.14, with no migration receipt.

### 2.2 Claude Code — `observed on this machine` + `from docs`

`observed`:

- `~/.claude/settings.json` (453 B): 11 keys, no `permissions` block and no `$schema` —
  `attribution`, `includeCoAuthoredBy`, `enabledPlugins`, `effortLevel`,
  `skipWorkflowUsageWarning`, `theme`, `autoCompactEnabled`, `switchModelsOnFlag`,
  `remoteControlAtStartup`, `agentPushNotifEnabled`.
- `~/.claude/settings.json.bak` (2026-08-26) contains `skipAutoPermissionPrompt: true`, a
  **permission-affecting** key that is absent from the live file. There is a backup, but no
  migration note, no receipt, and no diff a user can inspect.
- `~/.claude.json` (145 KB): 60+ top-level keys (the `jq keys` listing was truncated at 60) and
  `projects` entries for 40 workspace paths.
  It mixes sign-in-adjacent state (`oauthAccount`), MCP servers, per-project trust
  (`hasTrustDialogAccepted`), per-project `allowedTools` (empty for all 40), per-project
  `enabledMcpjsonServers`, session counters and last-run telemetry (`lastCost`, `lastModelUsage`,
  `lastTotalInputTokens`), feature-flag caches, onboarding flags, and `machineID`. Docs:
  "it writes for itself; you don't need to edit it." No schema.
- Credentials live apart in `~/.claude/.credentials.json` (mode `0600`, one key `claudeAiOauth`).
- Plugin install state is a third store: `installed_plugins.json` (versioned, `installPath` +
  `version` + timestamps) and `known_marketplaces.json`.
- No project `.claude/settings.json`/`settings.local.json` was found under `~/Workspace`
  (depth 6): project-level settings are unused here.

`from docs` [code.claude.com/docs/en/settings]:

- Precedence, highest first: **managed** (`managed-settings.json`/MDM/console) → **command line**
  (`--settings`, per session) → **project local** (`.claude/settings.local.json`) → **shared
  project** (`.claude/settings.json`) → **user** (`~/.claude/settings.json`).
- Lists merge rather than override (`permissions.allow` unions across files), but four keys have
  bespoke rules (`fallbackModel`, `modelPicker`, `availableModels`, `modelSettings`).
- Environment variables are **not a level**: for each key, the docs decide per pair whether the
  shell variable or the file key wins (`ANTHROPIC_MODEL` beats files; `ANTHROPIC_DEFAULT_MODEL`
  only applies if no file sets `model`).
- Exceptions and gates: a few security-sensitive keys honour a *stricter lower-level* value over
  managed; some keys never take effect from a repository file; `permissions.allow` from the
  shared project file waits for workspace trust while `deny`/`ask` apply immediately;
  `permissions.defaultMode` of `auto`/`bypassPermissions` is ignored from project/local files.
- Settings files are **strict JSON**: a `//` comment or trailing comma is a syntax error and is
  reported as a *Settings Error*. Individual bad entries produce a *Settings Warning* and are
  skipped while the rest stays in force.
- Reload: files are watched and most edits apply live; some keys (`model`, `effortLevel`) are
  read only at session start; MDM/console managed settings arrive on a schedule.
- `/status` lists which files loaded but, per the docs, "doesn't show which file supplied each
  key". `claude doctor` lists rejected entries. `/config` is a short menu (theme, editor mode,
  verbose) and writes different keys to **different files**: most to `~/.claude/settings.json`,
  a few to `.claude/settings.local.json`, global-config keys to `~/.claude.json`.

### 2.3 Codex — `observed on this machine` + source

`observed`: one TOML file, `~/.codex/config.toml` (198 lines, TOML comments available but unused):
`model`, `approvals_reviewer`, `personality`, `service_tier`; ~30 `[projects."<abs path>"]`
tables with `trust_level`; `[mcp_servers.*]` with nested `[mcp_servers.x.env]` and per-tool
`[mcp_servers.aseprite.tools.set_palette] approval_mode`; `[features]`; `[notice.model_migrations]`
(`"gpt-5.4" = "gpt-5.5"`); `[tui.model_availability_nux]`; `[marketplaces.*]`; `[plugins.*]`.
Credentials are separate (`~/.codex/auth.json`, mode `0600`; keys `OPENAI_API_KEY` (null),
`auth_mode`, `last_refresh`, `tokens`).

`from source` (`codex-rs/config/src`): Codex is the closest incumbent to what Intent should do and
still leaves gaps:

- `config_layer_source.rs:5-52` defines `ConfigLayerSource` with an explicit `precedence()`
  integer (PackagedDefaults −10, MDM 0, System 10, EnterpriseManaged 15, User 20, User+profile
  21, Project 25, SessionFlags 30, legacy managed 40/50). Provenance is a *layer* concept with
  human labels (`format_config_layer_source:78`).
- `strict_config.rs:25-134` uses `serde_ignored` to detect unknown fields and emits
  "Codex is ignoring N unrecognized configuration settings. Check for typos or deprecated
  settings.", naming file:key and offering targeted hints (`network_proxy` → use
  `[permissions.<name>.network]`, `allowed_permissions` → use `allowed_permission_profiles`,
  `features.include_view_image_tool` → `features.view_image`). **It is a warning, not a hard
  error** — the process continues.
- `diagnostics.rs:170-306` surfaces the first concrete per-file parse error with file:line:column
  and a caret line, explicitly so users get "a specific file and range rather than an opaque
  merged-layer failure".
- 864 KB of `~/.codex/.codex-global-state.json` sits beside `config.toml`: Codex also mixes state
  and configuration, just in a second file.

### 2.4 Intent today — `observed on this machine`

`telos-core/src/config.rs:76-82` loads `RrsiConfig` from **JSON** with `#[serde(default)]`
and this comment in the code: *"Unknown keys are ignored (same as the Python reference, which
parks them under `notes`)."* There is no schema version, no provenance, no comments, no
`intent config` surface, and `crates/intent-cli/src/main.rs` exposes only `run`, `status`, `tui`.
`docs/ARCHITECTURE.md` §5 already names a configured `intent.toml` credential source and a rule
that the source used per request MUST be logged as provenance — the mechanism the rest of this
study argues for. So Intent currently inherits the worst incumbent pattern (silent unknown keys)
while its own architecture already demands the fix.

## 3. Friction taxonomy

Tag: **obs** = observed on this machine; **docs** = from the official docs. One row per class,
multiple findings where they differ by harness.

| Class | Finding | Evidence | Tag |
|---|---|---|---|
| Discoverability | OpenCode's settings are spread across 5 files/3 formats; the TUI has no Settings menu. Claude Code has `/config`, but it is a short subset of keys. Codex has no settings menu at all. | §2.1, §2.2, §2.3; Claude docs `/config` | docs + obs |
| Precedence ambiguity | OpenCode documents 6–8 tiers including two directory conventions where *every* `.opencode` config beats *every* direct config; Claude Code has 5 tiers plus per-key exceptions, list-merge, and per-pair env precedence; Codex has 9 layer sources including legacy managed. | §2.1/2.2/2.3; `config_layer_source.rs:33-50` | docs |
| Silent failure — typos/unknown keys | Intent's `RrsiConfig::load` ignores unknown keys by design; Codex *warns* and continues; Claude Code warns and skips individual entries; OpenCode's strictness is contested (#7483 vs #6145). | `telos-core/src/config.rs:76-82`; `strict_config.rs:205-295`; Claude docs; issues | obs + docs |
| Silent failure — inert keys | OpenCode accepts `instructions` but "does not load its entries", and `share`/`username` "not supported yet"; Claude Code has keys that never apply from a repository file and scope-gated `permissions.defaultMode`. | OpenCode v2 docs; Claude docs | docs |
| No effective-config view | Claude Code's `/status` names loaded files but not the file that supplied each key; no per-key provenance is exposed. OpenCode has `opencode debug config` (resolved config) but the docs present it under managed-policy verification, not as a normal per-key view. Intent has none. | Claude docs; OpenCode v2 docs; `crates/intent-cli/src/main.rs` | docs + obs |
| Secret/config mixing | A generated plaintext `password` lives in `~/.config/opencode/service.json` (mode 0600); `~/.claude.json` mixes `oauthAccount` and per-project state with settings; OpenCode permits literal `apiKey` in config despite `{env:}`/`{file:}` support. By contrast Claude Code and Codex keep credentials in separate `0600` files. | §2.1–2.3 | obs + docs |
| Global vs per-project sprawl | The operator's Claude state has 40 per-project entries and OpenCode config is global-only, so the same setting's scope depends on the tool, not a rule. No project config exists in the repo tree for either tool. | `~/.claude.json` (`projects` = 40); no `.opencode`/`.claude` under `~/Workspace` | obs |
| Untyped / unschemed files | `~/.claude.json` has 60+ untyped keys and no schema; `service.json`, `cli.json`, `tui.json` have no schema or a partial one. OpenCode and Claude offer external editor schemas (`$schema`); the machine's Claude `settings.json` does not use one. | §2.1–2.3 | obs |
| GUI vs file drift | Claude Code's `/config` writes most keys to the user file, some to the project-local file, and global-config keys to `~/.claude.json` — which file changes depends on the key. `settings.json.bak` shows `skipAutoPermissionPrompt` living in a backup, not migrated. | Claude docs; `~/.claude/settings.json.bak` | docs + obs |
| Permission / allow-list footguns | `skipAutoPermissionPrompt` appears in the backup and is gone from the live file; `allowedTools` is empty for all 40 projects in `~/.claude.json`; Claude docs warn an untracked `settings.local.json` applies `allow` rules without the workspace-trust step; OpenCode's own docs default to "allows all operations". | §2.2; OpenCode docs | obs + docs |
| Model / provider / role mapping | Roles are implicit: OpenCode encodes models in per-agent Markdown frontmatter and per-session state; Claude Code's model is a settings key with env/flag overrides; Intent's role models are plain strings inside a JSON blob (`proposer_model`, …). No role registry with provenance exists in any of them. | §2.1/2.3; `telos-core/src/config.rs:38-41`; `ARCHITECTURE.md` §5 | obs |
| Error-message quality | Codex is the best of the three (unknown-key hints, file:line:col + caret, first per-file error). Claude distinguishes Settings Error from Warning. OpenCode's failure mode is `ConfigInvalidError` without a documented suggestion path. Intent returns `parse <path>: <serde message>` only. | `strict_config.rs`, `diagnostics.rs`; Claude docs; #7483 | docs + obs |
| Reset / export / import | No incumbent offers a first-class config import from another harness; only Codex ships an internal `[notice.model_migrations]` alias map. Backups exist (`settings.json.bak`, `agent.bak/`) but are unmanaged and unversioned. | `~/.codex/config.toml:161-162`; `~/.claude/settings.json.bak`; `~/.config/opencode/agent.bak/` | obs |
| Versioning / migration | Codex has `notice.model_migrations` and load-time layer migrations; Claude Code ships migration scripts in the mirror; OpenCode documents v1→v2 renames that "break old configs". None emits a diff receipt to the user. | §2.1–2.3; `docs/study/opencode.md` §6 | docs + obs |

### 3.1 The five worst observed problems

1. **A plaintext secret sits in a config file.** `~/.config/opencode/service.json` holds a
   `password` value in clear text (mode 0600; value not reproduced). It is a generated service
   password, not a provider key, but it is exactly the shape that trains users to accept secrets
   in config.
2. **Intent already ignores unknown keys.** `telos-core/src/config.rs:76-82` documents
   `Unknown keys are ignored`; a typo like `t_roundss` silently leaves `t_rounds` at its default
   and no gate can see it. This is the failure the design must make impossible.
3. **`~/.claude.json` is a 145 KB kitchen sink.** 60+ top-level keys, 40 project entries, mixing
   MCP config, trust, sign-in state, per-run telemetry and feature caches, with no schema and a
   docs instruction not to edit it.
4. **OpenCode's config is split and self-contradictory.** The same plugin is declared as
   `plugin` in `opencode.jsonc`, `plugins` in `cli.json` and `plugin` in `tui.json`; `provider`/
   `mcp` are v1-shaped while the binary is v2.0.14; `agent/` shadows `agent.bak/` and
   `.disabled` files are an ad-hoc delete. No effective view reconciles it.
5. **No per-key provenance anywhere.** Claude Code's own docs say `/status` "doesn't show which
   file supplied each key"; the operator cannot answer "why is this value what it is" without
   reading five files. That is the gap proven by `~/.claude/settings.json.bak` losing a
   permission key with no receipt.

## 4. Operator behaviour on this machine

`observed`: settings are near-static. Claude Code's user file holds 11 mostly-cosmetic keys with
no permissions block; every one of the 40 project entries has an empty `allowedTools`; no project
`.claude/` or `.opencode/` config exists under `~/Workspace`; OpenCode's global config has four
top-level keys. This matches `docs/study/operator-usage.md` §2 ("Model choice is mostly
set-and-forget", 6 model switches in 1188 sessions). The exceptions are all ad-hoc: `settings.json.bak`,
`agent.bak/`, `*.disabled`, and a hand-maintained `~/.codex/config.toml`. A config UX that only
optimises frequent edits would miss the real cost — the rare edit that is invisible, unreceipted
and hard to attribute.

## 5. What good looks like (borrowed, not copied)

Codex's `ConfigLayerSource` + strict-diagnostics design is the strongest incumbent pattern:
typed layers, explicit precedence, unknown keys named with a hint, and a concrete file:line:col.
Intent's design (`design/settings-design.md`) takes that spine but closes its two gaps:
unknown keys become **hard errors** (not warnings), and provenance is exposed **per effective
key** (not only per layer), with secrets by reference and every change emitted as an event.
