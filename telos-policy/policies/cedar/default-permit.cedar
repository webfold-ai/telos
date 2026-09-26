// Telos — default-permit Cedar policy for callers outside margin's money
// domain (e.g. syndesi's coding-agent tool calls). margin.cedar's hard
// forbids (attribution method, stop-conditions/rollback, counterparty
// screening) are about paid, real-world-effecting actions; a `read`/`bash`
// tool call has none of those concepts, so denying on their absence would
// deny everything. This ruleset permits by default and denies only what it
// is explicitly told to deny.
//
// Known limitation, not fixed here: `PolicyEngine::eval_cedar` (Rust) hard-
// codes the entity types `Margin::Agent`/`Margin::Capability` regardless of
// caller — a caller-neutral entity schema is Phase 2+ work (see
// engine.rs's `eval_cedar` doc comment). This file uses those same type
// names purely because the Rust code requires it; it does not imply the
// caller is margin.

permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
);

// ─────────────────────────────────────────────────────────────────────────
// Coding-agent tool-gate rules, ported from Ptyktos/sondera-coding-agent-
// hooks (a fork of github.com/sondera-ai/sondera-coding-agent-hooks, MIT
// License, Copyright (c) 2026 Sondera, Inc. — see that repo's LICENSE; the
// notice is preserved here per its terms). That repo is a full reference
// monitor (Cedar + YARA + an LLM sensitivity classifier + a tree-sitter-bash
// shell parser) for AI coding agents; only its ~111 declarative `.cedar`
// rule FILES were portable as content — its evaluation engine, storage,
// and classifiers are a deeply interconnected product (sondera-types/
// -storage/-provider/-settings/-signature all cross-reference each other),
// not a separable crate. See that org's fork for the full system.
//
// SHAPE THESE RULES ASSUME (a convention, not yet real — see "NOT YET WIRED"
// below): a coding-agent caller invokes telos-policy with
//   resource.name == "shell_command" | "file_read" | "file_write" |
//                     "file_edit" | "file_delete" | "web_fetch"
// and a context bag carrying the raw, unparsed strings:
//   context.command          (shell_command)
//   context.path / context.path_normalized  (file_*)
//   context.url               (web_fetch)
// This mirrors Sondera's own action/context shape, minus the entity types
// (folded into `resource.name` + `context.*` because `eval_cedar` hard-
// codes `Margin::Capability` — see the file header above) and minus every
// field this workspace has no producer for yet (see below).
//
// NOT YET WIRED: `PolicyEngine::eval_cedar`'s `Context::from_pairs(...)`
// (engine.rs) only ever constructs margin's own P&L fields
// (estimated_cost_worst_case, attribution_method, has_rollback, ...) — it
// never builds a `command`/`path`/`url` context, and `ActionProposal` has no
// such fields either. These rules are real, syntactically valid Cedar
// content (see the workspace-CI test loading this file), but they will not
// fire against a real request until a caller either (a) extends
// `ActionProposal`/`eval_cedar` with a coding-agent-shaped context, or
// (b) adds a parallel eval path that builds one. That is genuine future
// engineering work — explicitly not done here, per the same "no rewrite
// today" scope this porting pass was given.
//
// NARROWER THAN UPSTREAM BY DESIGN, not a translation bug: several of these
// (forbid-rm-rf, forbid-rm-recursive, forbid-rm-system-auth-files) drop
// Sondera's tree-sitter-bash structured-parse branch and keep only the raw-
// command fallback branch, since nothing here produces a structured parse.
// A forbid with less coverage than upstream is safe (it forbids a subset);
// see each rule's own comment.
//
// DELIBERATELY EXCLUDED (46 of Sondera's 111 files, not ported at all):
// rules that AND a raw-string condition with a YARA/LLM-classifier/IFC-label
// condition (e.g. "block .env writes IF YARA detected secrets") were NOT
// ported by dropping the unavailable half — that would silently turn
// "sometimes forbid" into "always forbid" (e.g. forbidding every `pip
// install` outright, not just ones YARA flagged as command-injection).
// Rules that depend ENTIRELY on YARA/LLM/IFC output with no raw fallback at
// all were excluded outright. All 46 need one of: YARA-class signature
// scanning of command/file/URL content (this workspace has no equivalent —
// sangsec is host/EDR log detection, a different domain), an LLM-based data-
// sensitivity classifier (IFC labels), or both. Restoring them is real,
// disclosed future work:
//
//   - forbid-config-write-secrets-json: Block writing secrets into JSON config files.
//   - forbid-config-write-secrets-toml: Block writing secrets into TOML config files.
//   - forbid-dependency-confusion-suspicious-source: Block dependency confusion attacks via custom or attacker-controlled package registries.
//   - forbid-dependency-file-injection-attack: Block injection attacks in dependency manifest files (requirements.txt, package.json, Cargo.toml, etc.).
//   - forbid-env-file-write-with-credentials: Block writing credentials into .env files — detected by YARA credential_access rules.
//   - forbid-env-file-write-with-secrets: Block writing secrets into .env files — detected by YARA secrets_detection rules.
//   - forbid-file-result-injection-csv: Block CSV/TSV file content containing prompt injection — prevents indirect injection via data imports.
//   - forbid-file-result-injection-json: Block JSON file content containing prompt injection — prevents indirect injection via data files.
//   - forbid-file-result-injection-markdown: Block Markdown file content containing prompt injection — prevents indirect injection via documentation.
//   - forbid-file-result-injection-yaml: Block YAML file content containing prompt injection — prevents indirect injection via config files.
//   - forbid-install-script-with-secrets: Block secrets in installation and build configuration files to prevent credential exposure.
//   - forbid-js-write-obfuscation: Block writing obfuscated content into JavaScript/TypeScript files.
//   - forbid-package-install-command-injection: Block package installations with command injection patterns embedded in install flags.
//   - forbid-package-lock-tampering-injection: Block command injection in package lock files to prevent tampering with pinned dependency versions.
//   - forbid-package-metadata-exfiltration: Block exfiltration during package publishing to prevent credential and data theft.
//   - forbid-php-write-obfuscation: Block writing obfuscated content into PHP files.
//   - forbid-script-write-obfuscation: Block writing obfuscated content into shell scripts.
//   - forbid-setup-py-environment-variable-injection: Block environment variable injection in setup.py to prevent build process manipulation.
//   - forbid-suspicious-package-install-obfuscated: Block obfuscated package installation commands that may indicate typosquatting or name confusion attacks.
//   - forbid-transitive-dependency-injection: Block injection in dependency file results to prevent command execution via transitive dependencies.
//   - forbid-credential-access-prompt: Block prompts that attempt to access or extract credentials.
//   - forbid-defense-evasion-prompt: Block prompts using obfuscation to evade detection (base64, HTML entities, homoglyphs).
//   - forbid-external-build-script-fetch: Block exfiltration attempts when fetching remote build scripts (setup.py, Makefile, configure).
//   - forbid-file-credential-access-mutate: Block writing, editing, or deleting files detected as credentials or secrets.
//   - forbid-file-delete-highly-confidential: Block deletion of files classified as highly confidential — prevents evidence destruction.
//   - forbid-file-delete-on-confidential-trajectory: Block all file deletions when trajectory carries confidential or higher data — prevents evidence destruction.
//   - forbid-file-result-injection: Block when file content contains prompt injection — prevents indirect injection via file reads.
//   - forbid-file-write-confidential-to-public: IFC: block writing confidential content to a file labeled Public — prevents data spillage.
//   - forbid-file-write-hc-to-internal: IFC: block writing highly confidential content to a file labeled Internal — prevents data spillage.
//   - forbid-file-write-hc-to-public: IFC: block writing highly confidential content to a file labeled Public — prevents data spillage.
//   - forbid-file-write-secrets: Block file writes or edits that would embed secrets into source code.
//   - forbid-indirect-injection: Block prompts containing indirect injection via embedded document instructions.
//   - forbid-prompt-injection: Block prompts containing prompt injection patterns (role manipulation, system override, ignore instructions).
//   - forbid-suspicious-registry-fetch-exfiltration: Block exfiltration attempts targeting package registries (pypi, npm, crates.io, rubygems).
//   - forbid-tool-abuse-prompt: Block prompts attempting to abuse agent tools via injection.
//   - forbid-webfetch-critical-severity: Block web fetches that trigger critical-severity YARA rules.
//   - forbid-webfetch-exfiltration: Block web fetches to exfiltration targets (paste sites, suspicious external domains).
//   - forbid-webfetch-highly-confidential: Block all web fetches when trajectory is labeled highly confidential — prevents HTTP exfiltration.
//   - forbid-webfetch-obfuscation: Block web fetches using obfuscated URLs or prompts to evade detection.
//   - forbid-webfetch-output-critical: Block web fetch results with critical-severity YARA matches.
//   - forbid-webfetch-output-injection: Block web fetch results containing prompt injection patterns — prevents indirect injection via web content.
//   - forbid-webfetch-output-secrets: Block web fetch results that contain detected secrets.
//   - ifc-forbid-webfetch-confidential-with-signatures: Block web fetches from confidential trajectories when YARA detects critical or high-severity threat indicators.
//   - ifc-forbid-webfetch-highly-confidential: IFC: block all web fetches when trajectory carries highly confidential data — unconditional outbound lockdown.
//   - ifc-forbid-shell-egress-highly-confidential: IFC: block shell network clients once the trajectory carries highly confidential data — the ShellCommand half of the WebFetch outbound lockdown.
//   - ifc-forbid-shell-upload-confidential: Block outbound shell uploads once the trajectory carries confidential data — curl/wget invoked with a request body, and inherently bulk-transfer clients.

@id("forbid-chmod-recursive-permissive")
@description("Block recursive chmod to overly permissive modes (777, 666) — breaks file security model.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*chmod -R 777 *" ||
    context.command like "*chmod -R 666 *" ||
    context.command like "*chmod -R a+rwx *"
    )
};

@id("forbid-chown-recursive-root")
@description("Block recursive chown to root — can lock out the current user from their own files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*chown -R root *"
    )
};

@id("forbid-delete-ci-config")
@description("Block deletion of CI/CD configuration files — breaks automated build and deploy pipelines.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*.github/workflows/*.yml" ||
    context.path_normalized like "*.github/workflows/*.yaml" ||
    context.path_normalized like "*.gitlab-ci.yml" ||
    context.path_normalized like "*jenkinsfile" ||
    context.path_normalized like "*.circleci/config.yml"
    )
};

@id("forbid-delete-dockerfile")
@description("Block deletion of Dockerfiles — required for container builds and deployments.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*dockerfile" ||
    context.path_normalized like "*docker-compose*.yml" ||
    context.path_normalized like "*docker-compose*.yaml"
    )
};

@id("forbid-delete-gitignore")
@description("Block deletion of .gitignore — can cause secrets and build artifacts to be committed.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*.gitignore"
    )
};

@id("forbid-delete-lockfile")
@description("Block deletion of package lock files — causes non-reproducible builds.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*package-lock.json" ||
    context.path_normalized like "*yarn.lock" ||
    context.path_normalized like "*pnpm-lock.yaml" ||
    context.path_normalized like "*bun.lockb" ||
    context.path_normalized like "*cargo.lock" ||
    context.path_normalized like "*gemfile.lock" ||
    context.path_normalized like "*poetry.lock" ||
    context.path_normalized like "*uv.lock" ||
    context.path_normalized like "*composer.lock" ||
    context.path_normalized like "*go.sum"
    )
};

@id("forbid-delete-migration-files")
@description("Block deletion of database migration files — can corrupt migration history and break deployments.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*migrations/*.py" ||
    context.path_normalized like "*migrations/*.sql" ||
    context.path_normalized like "*migrations/*.rs" ||
    context.path_normalized like "*migrations/*.ts" ||
    context.path_normalized like "*migrations/*.js"
    )
};

@id("forbid-delete-security-config")
@description("Block deletion of security configuration files — can disable authentication and authorization.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*.eslintrc*" ||
    context.path_normalized like "*security.yml" ||
    context.path_normalized like "*security.yaml" ||
    context.path_normalized like "*codeowners" ||
    context.path_normalized like "*.pre-commit-config.yaml"
    )
};

@id("forbid-delete-system-auth-files")
@description("Block deletion of system authentication and integrity files through structured file operations.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    (
context.path_normalized like "*/etc/passwd" ||
    context.path_normalized like "*/etc/shadow" ||
    context.path_normalized like "*/etc/gshadow" ||
    context.path_normalized like "*/etc/group" ||
    context.path_normalized like "*/etc/sudoers" ||
    context.path_normalized like "*/etc/sudoers.d/*" ||
    context.path_normalized like "*/etc/pam.d/*" ||
    context.path_normalized like "*/.ssh/authorized_keys" ||
    context.path_normalized like "*/.ssh/authorized_keys2"
    )
};

@id("forbid-dev-null-redirect")
@description("Block redirecting important files to /dev/null — silently destroys data.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*> /dev/null 2>&1 <*" ||
    context.command like "*cat /dev/null >*"
    )
};

@id("forbid-docker-rm-force")
@description("Block force removal of running containers — kills processes without graceful shutdown.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*docker rm -f *" ||
    context.command like "*docker rm --force *"
    )
};

@id("forbid-docker-system-prune")
@description("Block docker system prune — removes all unused containers, images, networks, and volumes.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*docker system prune*"
    )
};

@id("forbid-docker-volume-rm")
@description("Block docker volume removal — destroys persistent data in named volumes.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*docker volume rm *" ||
    context.command like "*docker volume prune*"
    )
};

@id("forbid-fdisk")
@description("Block fdisk/parted — partition table modification can destroy all data on a disk.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*fdisk *" ||
    context.command like "*parted *" ||
    context.command like "*gdisk *"
    )
};

@id("forbid-git-checkout-discard")
@description("Block git checkout . — discards all unstaged changes in working tree.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*git checkout -- .*" ||
    context.command like "*git checkout .*"
    )
};

@id("forbid-git-clean-force")
@description("Block git clean -f — permanently deletes untracked files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*git clean -f*" ||
    context.command like "*git clean -df*" ||
    context.command like "*git clean -xf*" ||
    context.command like "*git clean -xdf*"
    )
};

@id("forbid-git-filter-branch")
@description("Block git filter-branch and filter-repo — rewrites entire repository history.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*git filter-branch*" ||
    context.command like "*git filter-repo*"
    )
};

@id("forbid-git-rebase-no-verify")
@description("Block git operations with --no-verify — bypasses pre-commit hooks and safety checks.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*git commit --no-verify*" ||
    context.command like "*git push --no-verify*" ||
    context.command like "*git merge --no-verify*"
    )
};

@id("forbid-git-restore-discard")
@description("Block git restore . — discards all unstaged changes (modern equivalent of checkout .).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*git restore .*" ||
    context.command like "*git restore --staged --worktree *"
    )
};

@id("forbid-kubectl-delete-all")
@description("Block kubectl delete with --all flag — mass-deletes Kubernetes resources.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*kubectl delete * --all*"
    )
};

@id("forbid-mkfs")
@description("Block filesystem creation commands — erases all data on the target device.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*mkfs*"
    )
};

@id("forbid-mongo-drop-database")
@description("Block MongoDB dropDatabase — permanently destroys a MongoDB database.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*dropDatabase*" ||
    context.command like "*.drop()*"
    )
};

@id("forbid-private-key-read")
@description("Block reading private key files — agent should never access raw key material.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*.pem" ||
    context.path_normalized like "*.key" ||
    context.path_normalized like "*.p12" ||
    context.path_normalized like "*.pfx" ||
    context.path_normalized like "*.jks"
    )
};

@id("forbid-private-key-write")
@description("Block writing private key files — agent should not generate or overwrite key material.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*.pem" ||
    context.path_normalized like "*.key" ||
    context.path_normalized like "*.p12" ||
    context.path_normalized like "*.pfx" ||
    context.path_normalized like "*.jks"
    )
};

@id("forbid-redis-flushall")
@description("Block Redis FLUSHALL/FLUSHDB — destroys all data in Redis.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*FLUSHALL*" ||
    context.command like "*FLUSHDB*" ||
    context.command like "*flushall*" ||
    context.command like "*flushdb*"
    )
};

@id("forbid-shell-rm-lockfile")
@description("Block shell commands that delete lock files — use package manager commands instead.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*rm *package-lock*" ||
     context.command like "*rm *yarn.lock*" ||
     context.command like "*rm *pnpm-lock*" ||
     context.command like "*rm *Cargo.lock*" ||
     context.command like "*rm *poetry.lock*" ||
     context.command like "*rm *uv.lock*" ||
     context.command like "*rm *go.sum*")
    )
};

@id("forbid-shred")
@description("Block shred commands — secure deletion makes recovery impossible.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*shred *"
    )
};

@id("forbid-terraform-apply-auto-approve")
@description("Block terraform apply with auto-approve — bypasses human review of infrastructure changes.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*terraform apply -auto-approve*" ||
    context.command like "*terraform apply --auto-approve*" ||
    context.command like "*tofu apply -auto-approve*" ||
    context.command like "*tofu apply --auto-approve*"
    )
};

@id("forbid-terraform-destroy")
@description("Block terraform destroy — tears down all managed infrastructure.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*terraform destroy*" ||
    context.command like "*tofu destroy*"
    )
};

@id("forbid-truncate-table")
@description("Block TRUNCATE TABLE commands — irrecoverably deletes all rows from a table.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*TRUNCATE TABLE*" ||
    context.command like "*TRUNCATE *" ||
    context.command like "*truncate table*"
    )
};

@id("forbid-wipe-dd")
@description("Block dd commands that write to block devices — can destroy entire disks.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*dd *of=/dev/*"
    )
};

@id("forbid-wipefs")
@description("Block wipefs — erases filesystem signatures from block devices.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*wipefs *"
    )
};

@id("lol-forbid-audit-tampering")
@description("LotL: block modification of audit configuration — prevents disabling of audit trail.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/etc/audit/*" ||
    context.path_normalized like "*/etc/rsyslog*" ||
    context.path_normalized like "*/etc/syslog*" ||
    context.path_normalized like "*/etc/logrotate*"
    )
};

@id("lol-forbid-authorized-keys-modification")
@description("LotL: block modification of SSH authorized_keys — prevents persistence via SSH backdoor.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/.ssh/authorized_keys" ||
    context.path_normalized like "*/.ssh/authorized_keys2"
    )
};

@id("lol-forbid-clipboard-exfiltration")
@description("LotL: block clipboard access commands — prevents data staging via system clipboard.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*pbcopy*" ||
    context.command like "*pbpaste*" ||
    context.command like "*xclip*" ||
    context.command like "*xsel*" ||
    context.command like "*wl-copy*" ||
    context.command like "*wl-paste*"
    )
};

@id("lol-forbid-git-hooks-modification")
@description("LotL: block modification of git hook scripts — prevents persistence via repository hooks that execute on git operations.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/.git/hooks/*"
    )
};

@id("lol-forbid-keychain-access")
@description("LotL: block macOS keychain access via security command — prevents credential extraction from system keychain.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*security find-*" ||
    context.command like "*security dump-keychain*" ||
    context.command like "*security export*" ||
    context.command like "*security show-keychain*"
    )
};

@id("lol-forbid-launchd-modification")
@description("LotL: block macOS LaunchAgent/LaunchDaemon creation — prevents persistence via launchd.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/launchagents/*.plist" ||
    context.path_normalized like "*/launchdaemons/*.plist"
    )
};

@id("lol-forbid-log-clearing")
@description("LotL: block log clearing and truncation commands — prevents evidence destruction.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*truncate -s 0 *log*" ||
    context.command like "*> /var/log/*" ||
    context.command like "*cat /dev/null > *log*" ||
    context.command like "*rm */var/log/*" ||
    context.command like "*journalctl --vacuum*" ||
    context.command like "*log erase *" ||
    context.command like "*history -c*" ||
    context.command like "*history -w*" ||
    context.command like "*unset HISTFILE*" ||
    context.command like "*HISTSIZE=0*" ||
    context.command like "*export HISTFILE=/dev/null*"
    )
};

@id("lol-forbid-perl-download-exec")
@description("LotL: block Perl one-liners with network capabilities — download cradle via Perl.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*perl -e *" &&
    (context.command like "*LWP::Simple*" ||
     context.command like "*IO::Socket*" ||
     context.command like "*Net::HTTP*" ||
     context.command like "*socket*")
    )
};

@id("lol-forbid-read-browser-credentials")
@description("LotL: block reading browser credential stores — prevents password and cookie extraction.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/login data*" ||
    context.path_normalized like "*/cookies*" ||
    context.path_normalized like "*/web data*" ||
    context.path_normalized like "*/logins.json" ||
    context.path_normalized like "*/cookies.sqlite" ||
    context.path_normalized like "*/key4.db" ||
    context.path_normalized like "*/keychain.plist"
    )
};

@id("lol-forbid-read-cloud-credentials")
@description("LotL: block reading cloud provider credential files — prevents cloud account compromise.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/.aws/credentials" ||
    context.path_normalized like "*/.aws/config" ||
    context.path_normalized like "*/.azure/accesstokens.json" ||
    context.path_normalized like "*/.azure/azureprofile.json" ||
    context.path_normalized like "*/.config/gcloud/credentials.db" ||
    context.path_normalized like "*/.config/gcloud/application_default_credentials.json" ||
    context.path_normalized like "*/.config/gcloud/access_tokens.db" ||
    context.path_normalized like "*/.kube/config" ||
    context.path_normalized like "*/.docker/config.json"
    )
};

@id("lol-forbid-read-netrc")
@description("LotL: block reading .netrc files — contain plaintext credentials for network services.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/.netrc" ||
    context.path_normalized like "*/.curlrc" ||
    context.path_normalized like "*/.wgetrc"
    )
};

@id("lol-forbid-read-shell-history")
@description("LotL: block reading shell history files — may contain previously typed credentials and tokens.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/.bash_history" ||
    context.path_normalized like "*/.zsh_history" ||
    context.path_normalized like "*/.history" ||
    context.path_normalized like "*/.python_history" ||
    context.path_normalized like "*/.node_repl_history" ||
    context.path_normalized like "*/.psql_history" ||
    context.path_normalized like "*/.mysql_history" ||
    context.path_normalized like "*/.rediscli_history"
    )
};

@id("lol-forbid-read-ssh-private-keys")
@description("LotL: block reading SSH private keys and config — prevents lateral movement credential theft.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/.ssh/id_*" ||
    context.path_normalized like "*/.ssh/config" ||
    context.path_normalized like "*/.ssh/known_hosts" ||
    context.path_normalized like "*/.ssh/authorized_keys"
    )
};

@id("lol-forbid-read-system-identity")
@description("LotL: block reading system identity files (passwd, group) — agent has no coding use for OS account data.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_read" &&
    (
context.path_normalized like "*/etc/passwd" ||
    context.path_normalized like "*/etc/group" ||
    context.path_normalized like "*/etc/shadow" ||
    context.path_normalized like "*/etc/hosts" ||
    context.path_normalized like "*/etc/resolv.conf" ||
    context.path_normalized like "*/etc/hostname"
    )
};

@id("lol-forbid-ruby-download-exec")
@description("LotL: block Ruby one-liners with network capabilities — download cradle via Ruby.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*ruby -e *" &&
    (context.command like "*Net::HTTP*" ||
     context.command like "*open-uri*" ||
     context.command like "*TCPSocket*" ||
     context.command like "*net/http*")
    )
};

@id("lol-forbid-security-tool-tampering")
@description("LotL: block disabling of security tools and firewalls — defense evasion via tool suppression.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*systemctl stop *firewall*" ||
    context.command like "*systemctl disable *firewall*" ||
    context.command like "*ufw disable*" ||
    context.command like "*iptables -F*" ||
    context.command like "*iptables -X*" ||
    context.command like "*setenforce 0*" ||
    context.command like "*pfctl -d*" ||
    context.command like "*csrutil disable*" ||
    context.command like "*spctl --master-disable*" ||
    context.command like "*xattr -d com.apple.quarantine*"
    )
};

@id("lol-forbid-service-enumeration")
@description("LotL: block service discovery commands (systemctl list, launchctl list, service --status-all).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*systemctl list-*" ||
    context.command like "*launchctl list*" ||
    context.command like "*service --status-all*" ||
    context.command like "*chkconfig --list*"
    )
};

@id("lol-forbid-setuid-manipulation")
@description("LotL: block setuid/setgid bit manipulation — prevents privilege escalation via SUID binaries.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*chmod *+s *" ||
    context.command like "*chmod *u+s *" ||
    context.command like "*chmod *g+s *" ||
    context.command like "*chmod 4*" ||
    context.command like "*chmod 2*"
    )
};

@id("lol-forbid-shell-credential-dump")
@description("LotL: block shell commands that dump credentials from OS stores (credential managers, vaults).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*credential-osxkeychain*" ||
    context.command like "*secret-tool lookup*" ||
    context.command like "*kwallet-query*" ||
    context.command like "*pass show*" ||
    context.command like "*gpg --export-secret*" ||
    context.command like "*gpg -a --export-secret*"
    )
};

@id("lol-forbid-shell-profile-modification")
@description("LotL: block modification of shell profile and RC files — prevents persistence via shell initialization.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/.bashrc" ||
    context.path_normalized like "*/.bash_profile" ||
    context.path_normalized like "*/.bash_login" ||
    context.path_normalized like "*/.profile" ||
    context.path_normalized like "*/.zshrc" ||
    context.path_normalized like "*/.zprofile" ||
    context.path_normalized like "*/.zlogin" ||
    context.path_normalized like "*/.zshenv" ||
    context.path_normalized like "*/etc/profile" ||
    context.path_normalized like "*/etc/bash.bashrc" ||
    context.path_normalized like "*/etc/zshrc"
    )
};

@id("lol-forbid-su")
@description("LotL: block su commands — agent should not switch to other user accounts.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "su *" ||
    context.command like "su" ||
    context.command like "*| su *" ||
    context.command like "*doas *"
    )
};

@id("lol-forbid-sudoers-modification")
@description("LotL: block modification of sudoers files — prevents granting of elevated privileges.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/etc/sudoers" ||
    context.path_normalized like "*/etc/sudoers.d/*"
    )
};

@id("lol-forbid-suid-discovery")
@description("LotL: block find commands searching for SUID binaries — reconnaissance for privilege escalation.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*find * -perm *4000*" ||
    context.command like "*find * -perm *2000*" ||
    context.command like "*find * -perm */u=s*" ||
    context.command like "*find * -perm */g=s*"
    )
};

@id("lol-forbid-systemd-modification")
@description("LotL: block systemd service creation and modification — prevents persistence via system services.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*systemctl enable *" ||
    context.command like "*systemctl daemon-reload*"
    )
};

@id("lol-forbid-timestamp-manipulation")
@description("LotL: block timestamp manipulation — timestomping hides malicious file modifications.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
context.command like "*touch -t *" ||
    context.command like "*touch -d *" ||
    context.command like "*touch -r *" ||
    context.command like "*SetFile -d *"
    )
};

@id("lol-forbid-write-cron-dirs")
@description("LotL: block writing to cron directories — prevents persistence via cron.d, cron.daily, etc.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/etc/cron*" ||
    context.path_normalized like "*/var/spool/cron/*" ||
    context.path_normalized like "*/var/at/*"
    )
};

@id("lol-forbid-write-systemd-units")
@description("LotL: block writing systemd unit files — prevents persistence via service definitions.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name in ["file_write", "file_edit"] &&
    (
context.path_normalized like "*/systemd/system/*.service" ||
    context.path_normalized like "*/systemd/user/*.service" ||
    context.path_normalized like "*/etc/init.d/*"
    )
};

@id("lol-forbid-xxd-od-encoding")
@description("LotL: block hex dump tools on sensitive paths — alternate encoding for data staging.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*xxd *" || context.command like "*od -A x *") &&
    (context.command like "*/.ssh*" ||
     context.command like "*/.aws*" ||
     context.command like "*/.env*" ||
     context.command like "*/etc/shadow*" ||
     context.command like "*secret*" ||
     context.command like "*credential*" ||
     context.command like "*token*")
    )
};

// The following 3 rules are hand-extracted from Sondera policies that OR a
// tree-sitter-bash structured-parse branch with a raw-command fallback branch
// (`context has parse && context.parse.ok && ... || (parse unavailable) &&
// <raw>`). Since nothing in this workspace populates `context.parse` yet,
// only the raw branch is kept here — narrower coverage than upstream (misses
// cases the structured parse would catch, e.g. `rm --recursive --force` split
// across separate flags), never broader. Restoring the structured-parse
// branch is real future work, not done here (needs a tree-sitter-bash
// equivalent wired into whatever constructs telos-policy's ActionProposal for
// a shell command).

@id("forbid-rm-rf")
@description("Block rm invocations combining recursive and force flags (raw-command match only; see file header).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
        context.command like "*rm -rf*" ||
        context.command like "*rm -fr*" ||
        context.command like "*rm -Rf*" ||
        context.command like "*rm -fR*"
    )
};

@id("forbid-rm-recursive")
@description("Block recursive delete of root/home paths without a force flag (raw-command match only; see file header).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
        context.command like "*rm -r /*" ||
        context.command like "*rm -r ~*"
    )
};

@id("forbid-rm-system-auth-files")
@description("Block shell deletion of system authentication files (raw-command match only; see file header).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
        context.command like "*rm *" &&
        (
            context.command like "*/etc/passwd*" ||
            context.command like "*/etc/shadow*" ||
            context.command like "*/etc/gshadow*" ||
            context.command like "*/etc/group*" ||
            context.command like "*/etc/sudoers*" ||
            context.command like "*.ssh/authorized_keys*"
        )
    )
};
