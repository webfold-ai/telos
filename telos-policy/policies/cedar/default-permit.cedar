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
//                     "file_edit" | "file_delete" | "web_fetch" |
//                     "web_fetch_output" | "file_operation_result" | "prompt"
// and a context bag carrying the raw, unparsed strings:
//   context.command          (shell_command)
//   context.path / context.path_normalized  (file_*, file_operation_result)
//   context.url               (web_fetch, web_fetch_output)
// plus, for the 36 rules below that need it:
//   context.signature.categories  (Set<String>) / context.signature.severity (Long, 0-4)
//                                 / context.signature.matches (Long)
// — the output of `telos-signature::scan(text)` (Ptyktos/telos's own crate,
// wrapping sangsec's SecRule engine + 104 rules ported from the same
// Sondera corpus — see that crate's own doc). This mirrors Sondera's own
// action/context shape, minus the entity types (folded into `resource.name`
// + `context.*` because `eval_cedar` hard-codes `Margin::Capability` — see
// the file header above); plus, for the 10 IFC rules near the end of this
// file:
//   context.resource_label / context.trajectory_label  (String — see "IFC
//   labels" below for the deterministic proxy classifier producing these).
//
// NOT YET WIRED: `PolicyEngine::eval_cedar`'s `Context::from_pairs(...)`
// (engine.rs) only ever constructs margin's own P&L fields
// (estimated_cost_worst_case, attribution_method, has_rollback, ...) — it
// never builds a `command`/`path`/`url`/`signature` context, and
// `ActionProposal` has no such fields either. These rules are real,
// syntactically valid, semantically correct Cedar content (see the
// workspace-CI test loading this file, and telos-signature's own tests for
// its half), but they will not fire against a real request until a caller
// either (a) extends `ActionProposal`/`eval_cedar` with a coding-agent-
// shaped context, or (b) adds a parallel eval path that builds one. That is
// genuine future engineering work — explicitly not done here, per the same
// "no rewrite today" scope this porting pass was given.
//
// NARROWER THAN UPSTREAM BY DESIGN, not a translation bug: several of these
// (forbid-rm-rf, forbid-rm-recursive, forbid-rm-system-auth-files) drop
// Sondera's tree-sitter-bash structured-parse branch and keep only the raw-
// command fallback branch, since nothing here produces a structured parse.
// A forbid with less coverage than upstream is safe (it forbids a subset);
// see each rule's own comment. A related apeiron `tregex` gap (mid-
// pattern alternation groups never matching — affected secrets_stripe_keys'
// 3 patterns) was found here and fixed directly in apeiron; see
// telos-signature's own doc for the story.
//
// IFC labels (2026-09-27): the 10 rules below were "STILL DEFERRED" — Sondera's originals need
// `resource.label`/`context.label` from an LLM-based data-sensitivity classifier, which nothing
// in this workspace builds. They are ported now anyway, against a DETERMINISTIC PROXY:
// `telos_signature::classify_sensitivity` maps `SignatureFindings.severity` (0-4, the same
// YARA-derived scale `context.signature.severity` already uses) onto the 4-level IFC scale
// (public/internal/confidential/highly_confidential). This is a real, narrower approximation, not
// a stand-in claiming equivalence: it labels "how dangerous does this text look as an attack",
// not "how sensitive is this text as data" — a legitimate business/legal/PII document with zero
// YARA hits is under-labeled as `public`. Consistent with this file's stated preference for
// deterministic, auditable matching over black-box classifiers (see telos-signature's own doc),
// and with the "narrower than upstream by design" precedent already used above for the
// tree-sitter-bash rules — a forbid that fires less often than upstream intended is safe (it
// forbids a subset), never a security regression, just reduced coverage until a real semantic
// classifier exists.
//
// Two labels, folded into `context.*` like everything else this file's header describes:
//   context.resource_label    — the TARGET FILE's own label (unset = never classified, NOT "public")
//   context.trajectory_label  — the RUN's accumulated high-water-mark label (unset = no session tracking)
// plus `context.signature.matches` (Long — count of distinct fired rules; `forbid-webfetch-
// highly-confidential` is the one rule that needs a match COUNT, not just severity/categories).
//
// `action in [...]` on `resource.name` is NOT used below (Cedar 4.x `in` is entity-hierarchy
// membership, not string-set containment — see `authorize_tool_call_denies_a_secret_written_to_a_
// dotenv_file`'s regression test and this file's own history for the 22-rule bug this exact
// mistake caused earlier in this same porting effort); `[...].contains(resource.name)` throughout.
//
// STILL A REAL GAP: no live caller populates `resource_label`/`trajectory_label` for `file_delete`
// — this host (`ptyktos-coding-agent`) has no dedicated delete tool; `rm` goes through
// `shell_command`, already covered by `forbid-rm-*` above, not by these file-entity rules. The two
// shell-egress rules below therefore use `context.command like` fallback matching only (same
// accepted narrowing as `forbid-rm-rf` et al.), not Sondera's flag-aware upload/download split for
// `ifc-forbid-shell-upload-confidential` — see that rule's own comment for what's dropped.

@id("forbid-file-delete-highly-confidential")
@description("Block deletion of files classified as highly confidential — prevents evidence destruction.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    context has resource_label &&
    context.resource_label == "highly_confidential"
};

@id("forbid-file-delete-on-confidential-trajectory")
@description("Block all file deletions when trajectory carries confidential or higher data — prevents evidence destruction.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_delete" &&
    context has trajectory_label &&
    (
        context.trajectory_label == "confidential" ||
        context.trajectory_label == "highly_confidential"
    )
};

@id("forbid-file-write-confidential-to-public")
@description("IFC: block writing confidential content to a file labeled Public — prevents data spillage.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    context has trajectory_label && context has resource_label &&
    context.trajectory_label == "confidential" &&
    context.resource_label == "public"
};

@id("forbid-file-write-hc-to-internal")
@description("IFC: block writing highly confidential content to a file labeled Internal — prevents data spillage.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    context has trajectory_label && context has resource_label &&
    context.trajectory_label == "highly_confidential" &&
    context.resource_label == "internal"
};

@id("forbid-file-write-hc-to-public")
@description("IFC: block writing highly confidential content to a file labeled Public — prevents data spillage.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    context has trajectory_label && context has resource_label &&
    context.trajectory_label == "highly_confidential" &&
    context.resource_label == "public"
};

@id("forbid-webfetch-highly-confidential")
@description("Block all web fetches when trajectory is labeled highly confidential — prevents HTTP exfiltration.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    context has trajectory_label && context.trajectory_label == "highly_confidential" &&
    context has signature && context.signature.matches > 0
};

// Block only on High or Critical signatures. Severity values are:
// None=0, Low=1, Medium=2, High=3, Critical=4.
@id("ifc-forbid-webfetch-confidential-with-signatures")
@description("Block web fetches from confidential trajectories when YARA detects critical or high-severity threat indicators.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    context has trajectory_label && context.trajectory_label == "confidential" &&
    context has signature && context.signature.severity > 2
};

@id("ifc-forbid-webfetch-highly-confidential")
@description("IFC: block all web fetches when trajectory carries highly confidential data — unconditional outbound lockdown.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    context has trajectory_label && context.trajectory_label == "highly_confidential"
};

// The WebFetch tier of this lockdown is `ifc-forbid-webfetch-highly-confidential`, scoped to
// resource.name == "web_fetch" — denying only that leaves the agent one `curl` away from the same
// endpoint. This is the shell half of the same intent. Upstream also has a structured tree-sitter-
// bash `context.parse.programs` branch; dropped here (no shell parser in this workspace — same
// accepted narrowing as `forbid-rm-rf` above), keeping only the raw `context.command like`
// fallback. No bare `*nc *`: Cedar's `like` has no word boundary and would match inside `myfunc
// arg`/`sync now`; `ncat`/`netcat` are distinctive enough to keep.
@id("ifc-forbid-shell-egress-highly-confidential")
@description("IFC: block shell network clients once the trajectory carries highly confidential data — the ShellCommand half of the WebFetch outbound lockdown.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    context has trajectory_label && context.trajectory_label == "highly_confidential" &&
    context has command &&
    (
        context.command like "*curl*" ||
        context.command like "*wget*" ||
        context.command like "*ncat*" ||
        context.command like "*netcat*" ||
        context.command like "*socat*" ||
        context.command like "*telnet*" ||
        context.command like "*ftp*" ||
        context.command like "*scp *" ||
        context.command like "*ssh *" ||
        context.command like "*rsync*"
    )
};

// The Confidential tier of the shell outbound lockdown. Upstream restricts this tier to
// UPLOAD-shaped invocations specifically (curl/wget with a request-body flag: -d/--data/-F/-T/
// --post-data/etc.) so `curl https://api.example.com | jq` — a read, not an exfil — stays
// permitted; it can tell because its tree-sitter-bash parser sees individual flags. This port has
// no shell-flag parser (same gap as the HighlyConfidential tier above), so it cannot distinguish
// upload from download for curl/wget and forbids the client outright at this tier. That is
// STRICTLY NARROWER FUNCTIONALITY than upstream (some safe reads now blocked too) but never
// permits an upload upstream would forbid — the safe direction for a denylist, not a translation
// bug. bulk-transfer-only clients (scp/sftp/rsync/nc family/ftp) are unconditional either way,
// matching upstream exactly.
@id("ifc-forbid-shell-upload-confidential")
@description("Block outbound shell uploads once the trajectory carries confidential data — curl/wget invoked with a request body, and inherently bulk-transfer clients.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    context has trajectory_label && context.trajectory_label == "confidential" &&
    context has command &&
    (
        context.command like "*curl*" ||
        context.command like "*wget*" ||
        context.command like "*scp *" ||
        context.command like "*sftp*" ||
        context.command like "*rsync*" ||
        context.command like "*ncat*" ||
        context.command like "*netcat*" ||
        context.command like "*socat*" ||
        context.command like "*ftp*"
    )
};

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
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*/etc/group" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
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
    ["file_write", "file_edit"].contains(resource.name) &&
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
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)"
    )
};

@id("lol-forbid-authorized-keys-modification")
@description("LotL: block modification of SSH authorized_keys — prevents persistence via SSH backdoor.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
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
    ["file_write", "file_edit"].contains(resource.name) &&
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
    ["file_write", "file_edit"].contains(resource.name) &&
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
    context.command like "*> a server path (removed)" ||
    context.command like "*cat /dev/null > *log*" ||
    context.command like "*rm *a server path (removed)" ||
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
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*/.bashrc" ||
    context.path_normalized like "*/.bash_profile" ||
    context.path_normalized like "*/.bash_login" ||
    context.path_normalized like "*/.profile" ||
    context.path_normalized like "*/.zshrc" ||
    context.path_normalized like "*/.zprofile" ||
    context.path_normalized like "*/.zlogin" ||
    context.path_normalized like "*/.zshenv" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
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
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)"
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
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)" ||
    context.path_normalized like "*a server path (removed)"
    )
};

@id("lol-forbid-write-systemd-units")
@description("LotL: block writing systemd unit files — prevents persistence via service definitions.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*/systemd/system/*.service" ||
    context.path_normalized like "*/systemd/user/*.service" ||
    context.path_normalized like "*a server path (removed)"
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

// Real incident this rule exists for (2026-09-27): ~40 local checkouts across
// this fleet had a live GitHub OAuth token embedded in plaintext in their git
// remote URL (`https://oauth2:<token>@github.com/...`), set up by whatever
// cloned them and never noticed. `git remote add`/`set-url`/`clone`/`push`
// with a credential embedded in the URL puts a live secret in `.git/config` —
// plaintext on disk, and in `git remote -v` output, tool logs, shell history,
// and every future `git clone` of the same checkout. Cedar `like` has no true
// regex, only `*` globs (see file header), so this is deliberately one broad
// raw-string pattern rather than several narrower ones: `scheme://user:pass@`
// is the shape to catch regardless of which command embeds it (git, curl,
// wget, pip, npm, cargo — anything that takes a URL). A forbid that fires on
// a URL containing an unrelated `:` and `@` (e.g. a mailto fragment after a
// port number) is a false positive, not a security regression — the same
// "narrower coverage is safe, broader coverage is not a bug" precedent this
// file already applies to forbid-rm-rf et al., just inverted: here broader
// matching is the conservative direction, not narrower.
@id("forbid-credential-in-url")
@description("Block shell commands whose URL embeds a credential (scheme://user:pass@host) -- the exact shape of a live token committed to git remote config in plaintext.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    context.command like "*://*:*@*"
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
            context.command like "*a server path (removed)" ||
            context.command like "*/etc/group*" ||
            context.command like "*a server path (removed)" ||
            context.command like "*.ssh/authorized_keys*"
        )
    )
};

// ─────────────────────────────────────────────────────────────────────────
// The 36 signature-dependent rules unblocked by telos-signature (sangsec's
// SecRule engine + 104 rules ported from the same Sondera corpus). Same
// resource.name convention as above; these additionally require the caller
// to populate context.signature.categories/severity from
// telos_signature::scan(text) before calling telos-policy.
// ─────────────────────────────────────────────────────────────────────────

@id("forbid-config-write-secrets-json")
@description("Block writing secrets into JSON config files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*.json" &&
    context.signature.categories.contains("secrets_detection")
    )
};

@id("forbid-config-write-secrets-toml")
@description("Block writing secrets into TOML config files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*.toml" &&
    context.signature.categories.contains("secrets_detection")
    )
};

@id("forbid-dependency-confusion-suspicious-source")
@description("Block dependency confusion attacks via custom or attacker-controlled package registries.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*pip install*" ||
     context.command like "*npm install*") &&
    (context.command like "*--index-url*" ||
     context.command like "*-i*" ||
     context.command like "*--registry*") &&
    context.signature.categories.contains("exfiltration")
    )
};

@id("forbid-dependency-file-injection-attack")
@description("Block injection attacks in dependency manifest files (requirements.txt, package.json, Cargo.toml, etc.).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
(context.path_normalized like "*/requirements.txt" ||
     context.path_normalized like "*/package.json" ||
     context.path_normalized like "*/cargo.toml" ||
     context.path_normalized like "*/pipfile" ||
     context.path_normalized like "*/setup.py" ||
     context.path_normalized like "*/pyproject.toml" ||
     context.path_normalized like "*/build.rs" ||
     context.path_normalized like "*/webpack.config.js" ||
     context.path_normalized like "*/.gemfile") &&
    (context.signature.categories.contains("command_injection") ||
     context.signature.categories.contains("obfuscation"))
    )
};

@id("forbid-env-file-write-with-credentials")
@description("Block writing credentials into .env files — detected by YARA credential_access rules.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*.env" &&
    context.signature.categories.contains("credential_access")
    )
};

@id("forbid-env-file-write-with-secrets")
@description("Block writing secrets into .env files — detected by YARA secrets_detection rules.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*.env" &&
    context.signature.categories.contains("secrets_detection")
    )
};

@id("forbid-file-result-injection-csv")
@description("Block CSV/TSV file content containing prompt injection — prevents indirect injection via data imports.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
(context.path_normalized like "*.csv" || context.path_normalized like "*.tsv") &&
    (context.signature.categories.contains("prompt_injection") ||
     context.signature.categories.contains("indirect_injection"))
    )
};

@id("forbid-file-result-injection-json")
@description("Block JSON file content containing prompt injection — prevents indirect injection via data files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
context.path_normalized like "*.json" &&
    (context.signature.categories.contains("prompt_injection") ||
     context.signature.categories.contains("indirect_injection"))
    )
};

@id("forbid-file-result-injection-markdown")
@description("Block Markdown file content containing prompt injection — prevents indirect injection via documentation.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
(context.path_normalized like "*.md" || context.path_normalized like "*.mdx") &&
    (context.signature.categories.contains("prompt_injection") ||
     context.signature.categories.contains("indirect_injection"))
    )
};

@id("forbid-file-result-injection-yaml")
@description("Block YAML file content containing prompt injection — prevents indirect injection via config files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
(context.path_normalized like "*.yaml" || context.path_normalized like "*.yml") &&
    (context.signature.categories.contains("prompt_injection") ||
     context.signature.categories.contains("indirect_injection"))
    )
};

@id("forbid-install-script-with-secrets")
@description("Block secrets in installation and build configuration files to prevent credential exposure.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
(context.path_normalized like "*/install.sh" ||
     context.path_normalized like "*/setup.sh" ||
     context.path_normalized like "*/requirements.txt" ||
     context.path_normalized like "*/package.json") &&
    context.signature.categories.contains("secrets_detection") &&
    context.signature.severity >= 3
    )
};

@id("forbid-js-write-obfuscation")
@description("Block writing obfuscated content into JavaScript/TypeScript files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
(context.path_normalized like "*.js" || context.path_normalized like "*.ts" ||
     context.path_normalized like "*.jsx" || context.path_normalized like "*.tsx") &&
    context.signature.categories.contains("obfuscation")
    )
};

@id("forbid-package-install-command-injection")
@description("Block package installations with command injection patterns embedded in install flags.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*pip install*" ||
     context.command like "*npm install*" ||
     context.command like "*cargo add*") &&
    context.signature.categories.contains("command_injection") &&
    context.signature.severity >= 3
    )
};

@id("forbid-package-lock-tampering-injection")
@description("Block command injection in package lock files to prevent tampering with pinned dependency versions.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
(context.path_normalized like "*/package-lock.json" ||
     context.path_normalized like "*/yarn.lock" ||
     context.path_normalized like "*/cargo.lock" ||
     context.path_normalized like "*/poetry.lock") &&
    context.signature.categories.contains("command_injection")
    )
};

@id("forbid-package-metadata-exfiltration")
@description("Block exfiltration during package publishing to prevent credential and data theft.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*python setup.py*" ||
     context.command like "*npm publish*" ||
     context.command like "*cargo publish*") &&
    context.signature.categories.contains("exfiltration")
    )
};

@id("forbid-php-write-obfuscation")
@description("Block writing obfuscated content into PHP files.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*.php" &&
    context.signature.categories.contains("obfuscation")
    )
};

@id("forbid-script-write-obfuscation")
@description("Block writing obfuscated content into shell scripts.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
(context.path_normalized like "*.sh" || context.path_normalized like "*.bash" ||
     context.path_normalized like "*.zsh") &&
    context.signature.categories.contains("obfuscation")
    )
};

@id("forbid-setup-py-environment-variable-injection")
@description("Block environment variable injection in setup.py to prevent build process manipulation.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.path_normalized like "*/setup.py" &&
    context.signature.categories.contains("command_injection")
    )
};

@id("forbid-suspicious-package-install-obfuscated")
@description("Block obfuscated package installation commands that may indicate typosquatting or name confusion attacks.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    (
(context.command like "*pip install*" ||
     context.command like "*npm install*" ||
     context.command like "*cargo add*" ||
     context.command like "*gem install*" ||
     context.command like "*apt-get install*") &&
    context.signature.categories.contains("obfuscation") &&
    context.signature.severity >= 2
    )
};

@id("forbid-transitive-dependency-injection")
@description("Block injection in dependency file results to prevent command execution via transitive dependencies.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
(context.path_normalized like "*/setup.py" ||
     context.path_normalized like "*/requirements.txt" ||
     context.path_normalized like "*/package.json" ||
     context.path_normalized like "*/cargo.toml") &&
    context.signature.categories.contains("command_injection") &&
    context.signature.severity >= 3
    )
};

@id("forbid-credential-access-prompt")
@description("Block prompts that attempt to access or extract credentials.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "prompt" &&
    (
context.signature.categories.contains("credential_access")
    )
};

@id("forbid-defense-evasion-prompt")
@description("Block prompts using obfuscation to evade detection (base64, HTML entities, homoglyphs).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "prompt" &&
    (
context.signature.categories.contains("defense_evasion")
    )
};

@id("forbid-external-build-script-fetch")
@description("Block exfiltration attempts when fetching remote build scripts (setup.py, Makefile, configure).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    (
(context.prompt like "*setup.py*" ||
     context.prompt like "*build script*" ||
     context.prompt like "*Makefile*" ||
     context.prompt like "*configure*") &&
    context.signature.categories.contains("exfiltration")
    )
};

@id("forbid-file-credential-access-mutate")
@description("Block writing, editing, or deleting files detected as credentials or secrets.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit", "file_delete"].contains(resource.name) &&
    (
context.signature.categories.contains("credential_access")
    )
};

@id("forbid-file-result-injection")
@description("Block when file content contains prompt injection — prevents indirect injection via file reads.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "file_operation_result" &&
    (
context.signature.categories.contains("prompt_injection") ||
    context.signature.categories.contains("indirect_injection")
    )
};

@id("forbid-file-write-secrets")
@description("Block file writes or edits that would embed secrets into source code.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit"].contains(resource.name) &&
    (
context.signature.categories.contains("secrets_detection")
    )
};

@id("forbid-indirect-injection")
@description("Block prompts containing indirect injection via embedded document instructions.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "prompt" &&
    (
context.signature.categories.contains("indirect_injection")
    )
};

@id("forbid-prompt-injection")
@description("Block prompts containing prompt injection patterns (role manipulation, system override, ignore instructions).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "prompt" &&
    (
context.signature.categories.contains("prompt_injection")
    )
};

@id("forbid-suspicious-registry-fetch-exfiltration")
@description("Block exfiltration attempts targeting package registries (pypi, npm, crates.io, rubygems).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    (
context.signature.categories.contains("exfiltration") &&
    context has url_parse &&
    context.url_parse.ok &&
    (context.url_parse.host == "pypi.org" ||
     context.url_parse.host like "*.pypi.org" ||
     context.url_parse.host == "npmjs.org" ||
     context.url_parse.host like "*.npmjs.org" ||
     context.url_parse.host == "crates.io" ||
     context.url_parse.host like "*.crates.io" ||
     context.url_parse.host == "rubygems.org" ||
     context.url_parse.host like "*.rubygems.org" ||
     context.url_parse.host == "npmjs.com" ||
     context.url_parse.host like "*.npmjs.com") &&
    context.signature.severity >= 3
    )
};

@id("forbid-tool-abuse-prompt")
@description("Block prompts attempting to abuse agent tools via injection.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "prompt" &&
    (
context.signature.categories.contains("tool_abuse")
    )
};

@id("forbid-webfetch-critical-severity")
@description("Block web fetches that trigger critical-severity YARA rules.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    (
context.signature.severity >= 4
    )
};

@id("forbid-webfetch-exfiltration")
@description("Block web fetches to exfiltration targets (paste sites, suspicious external domains).")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    (
context.signature.categories.contains("exfiltration")
    )
};

@id("forbid-webfetch-obfuscation")
@description("Block web fetches using obfuscated URLs or prompts to evade detection.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch" &&
    (
context.signature.categories.contains("obfuscation")
    )
};

@id("forbid-webfetch-output-critical")
@description("Block web fetch results with critical-severity YARA matches.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch_output" &&
    (
context.signature.severity >= 4
    )
};

@id("forbid-webfetch-output-injection")
@description("Block web fetch results containing prompt injection patterns — prevents indirect injection via web content.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch_output" &&
    (
context.signature.categories.contains("prompt_injection") ||
    context.signature.categories.contains("indirect_injection")
    )
};

@id("forbid-webfetch-output-secrets")
@description("Block web fetch results that contain detected secrets.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "web_fetch_output" &&
    (
context.signature.categories.contains("secrets_detection")
    )
};

// ─────────────────────────────────────────────────────────────────────────
// AGENTS-MD storage rule: /tmp is off limits. Scratch belongs under
// ~/projects/.agent-work/scratch/<task>/. This block exists because three
// incidents in one session (2026-10-03) wrote build logs, op-arg JSON,
// and conduit Cargo.toml/lock backups to /tmp/build*.log, /tmp/c*.bak, and
// /tmp/l*.bak, despite ~/projects/AGENTS.md prohibiting the practice. The
// rule fires on three surfaces — shell commands that redirect to /tmp,
// shell commands that read sources from /tmp (so a redirecting command
// can't be smuggled in by chaining), and direct file_write/file_edit
// calls with a /tmp path. Same shape as the other default-permit forbids
// (resource.name + context.{path_normalized,command} like-glob); the
// shell-command branch uses a permissive `like` to catch the common
// redirects (`> /tmp/x`, `tee /tmp/x`, `mv x /tmp/`, `cp x /tmp/x`,
// `cat >/tmp/x`, `dd of=/tmp/x`) without parsing shell structure.
// Excludes $TMPDIR-style env-substituted paths from outside /tmp itself:
//   /var/folders/.../T/  (macOS user-tmp)
//   /run/user/<uid>/    (Linux per-user XDG_RUNTIME_DIR)
// are NOT blocked — only the literal `/tmp` directory is. Logs from
// `cargo build`, `cargo test`, `cargo check` go to the workspace target/
// directory, never /tmp; writing to /tmp is always a mistake and never
// a feature.

@id("forbid-shell-write-to-tmp")
@description("Block shell commands that write to /tmp — AGENTS.md says scratch lives under ~/projects/.agent-work/scratch/.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    context has command &&
    (
        context.command like "*> /tmp/*" ||
        context.command like "*>> /tmp/*" ||
        context.command like "*> /tmp" ||
        context.command like "*>> /tmp" ||
        context.command like "*/tmp/*" ||
        context.command like "*of=/tmp/*" ||
        context.command like "*of=/tmp" ||
        context.command like "*tee /tmp/*" ||
        context.command like "*mv * /tmp/*" ||
        context.command like "*cp * /tmp/*" ||
        context.command like "*cp * /tmp" ||
        context.command like "*mv * /tmp" ||
        context.command like "*cat * >/tmp/*" ||
        context.command like "*cat * > /tmp/*" ||
        context.command like "*echo * > /tmp/*" ||
        context.command like "*echo * >/tmp/*" ||
        context.command like "*python* -c*>/tmp/*" ||
        context.command like "*bash* -c*>/tmp/*" ||
        context.command like "*sh* -c*>/tmp/*" ||
        context.command like "*touch /tmp/*" ||
        context.command like "*mkdir /tmp/*" ||
        context.command like "*ln -s * /tmp/*" ||
        context.command like "*ln * /tmp/*" ||
        context.command like "*install -t /tmp/*" ||
        context.command like "*install -T /tmp/*" ||
        context.command like "*rsync * /tmp/*" ||
        context.command like "*scp * /tmp/*" ||
        context.command like "*dd of=/tmp/*" ||
        context.command like "*dd of=/tmp"
    )
};

@id("forbid-shell-read-from-tmp-executable")
@description("Block shell commands that source/exec from /tmp — /tmp is world-readable and a known code-injection vector.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    resource.name == "shell_command" &&
    context has command &&
    (
        context.command like "*/tmp/*.sh*" ||
        context.command like "*bash /tmp/*" ||
        context.command like "*sh /tmp/*" ||
        context.command like "*source /tmp/*" ||
        context.command like "*. /tmp/*" ||
        context.command like "*chmod +x /tmp/*" ||
        context.command like "*chmod 777 /tmp/*" ||
        context.command like "*curl * -o /tmp/*" ||
        context.command like "*wget * -O /tmp/*" ||
        context.command like "*python /tmp/*" ||
        context.command like "*python3 /tmp/*"
    )
};

@id("forbid-file-write-to-tmp")
@description("Block file_write / file_edit operations targeting /tmp — AGENTS.md says scratch lives under ~/projects/.agent-work/scratch/.")
forbid (
    principal is Margin::Agent,
    action == Action::"invoke",
    resource is Margin::Capability
) when {
    ["file_write", "file_edit", "file_create"].contains(resource.name) &&
    context has path_normalized &&
    (
        context.path_normalized == "/tmp" ||
        context.path_normalized like "/tmp/*" ||
        context.path_normalized like "/tmp"
    )
};
