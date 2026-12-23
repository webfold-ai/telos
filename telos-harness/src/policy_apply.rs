//! Applying an owner-floor policy table: ONE command, validated as a whole, installed atomically,
//! with the before/after hashes and the diff recorded by the command itself (Orca item 547).
//!
//! ## Why this exists
//!
//! The owner-placed policies (R-C's `remote-build-policy.json`, R-P's `placement-policy.json`) used
//! to change by pasting JSON into `~/.config/telos/`. A paste is not reviewable, not validated, not
//! recorded, and a half-paste leaves a policy that judges with one row missing. This module is the
//! apply behind `telos-hook policy apply`: the policy table is a file, the whole table is validated
//! by the same parser the hook uses, and only a table that parses completely is installed.
//!
//! ## The guarantees, each one a test
//!
//! * **All-or-nothing.** Every table is read and validated before anything is written. One invalid
//!   row refuses the WHOLE apply: no destination changes, not even for the tables that were valid.
//! * **Atomic per file, rolled back across files.** A table is written beside its destination and
//!   renamed over it. If a later rename fails, every destination already renamed is restored from
//!   its original bytes, so the set of policies is never half-old and half-new.
//! * **Recorded.** The command hashes each destination before and after (SHA-256) and writes a
//!   receipt carrying both hashes and the unified diff. A receipt is evidence; the policy's values
//!   live in it, so it belongs wherever the policy belongs, never in a public tree.
//! * **No silent narrowing.** A remote-build table that drops a host the live policy names is
//!   refused unless `--allow-narrow` is given: a widening applied out of order must not remove a
//!   later one.
//!
//! The policy tables themselves are not committed to this public repository: the real values are
//! internal. This module is the mechanism; the table it applies is the owner's private one.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use telos_pure_core::hash::{sha256 as digest_sha256, to_hex};

use crate::owner_floor::{self, Placement, PolicySource, RemoteBuild, RemoteBuildSource};

/// Which owner-floor policy a table is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyKind {
    /// R-P: `placement-policy.json`.
    Placement,
    /// R-C: `remote-build-policy.json`.
    RemoteBuild,
}

impl PolicyKind {
    /// The name used in messages and in the receipt.
    pub fn as_str(self) -> &'static str {
        match self {
            PolicyKind::Placement => "placement",
            PolicyKind::RemoteBuild => "remote-build",
        }
    }

    /// The host path chain the hook resolves this policy through, in order (config dir first,
    /// then `/etc`). The hook reads the FIRST path that holds a file.
    pub fn paths(self) -> Vec<PathBuf> {
        let xdg = std::env::var("XDG_CONFIG_HOME").ok();
        let home = std::env::var("HOME").ok();
        match self {
            PolicyKind::Placement => owner_floor::policy_paths(xdg.as_deref(), home.as_deref()),
            PolicyKind::RemoteBuild => {
                owner_floor::remote_build_policy_paths(xdg.as_deref(), home.as_deref())
            }
        }
    }

    /// The first host path the hook reads this policy from (the same resolution the hook uses).
    pub fn destination(self) -> PathBuf {
        self.paths()
            .into_iter()
            .next()
            .unwrap_or_else(|| match self {
                PolicyKind::Placement => PathBuf::from(owner_floor::SYSTEM_POLICY_PATH),
                PolicyKind::RemoteBuild => {
                    PathBuf::from(owner_floor::REMOTE_BUILD_SYSTEM_POLICY_PATH)
                }
            })
    }

    /// The path that holds the policy IN FORCE: the first of [`Self::paths`] that exists. When
    /// none exists the primary destination is reported (an absent policy).
    pub fn effective(self) -> PathBuf {
        let chain = self.paths();
        chain
            .iter()
            .find(|p| p.exists())
            .cloned()
            .unwrap_or_else(|| self.destination())
    }
}

/// One table to apply: where its reviewed text is, and where the hook reads it from.
#[derive(Clone, Debug)]
pub struct PolicyInput {
    pub kind: PolicyKind,
    pub source: PathBuf,
    pub destination: PathBuf,
    /// The path to compare against for narrowing when it is not [`Self::destination`] (a test,
    /// or an `/etc`-resident live table while the write goes to the config-dir path).
    pub live: Option<PathBuf>,
}

impl PolicyInput {
    /// A table applied to this host's resolved policy path.
    pub fn to_host(kind: PolicyKind, source: impl Into<PathBuf>) -> Self {
        let destination = kind.destination();
        PolicyInput {
            kind,
            source: source.into(),
            destination,
            live: None,
        }
    }

    /// A table applied to an explicit destination (a test, or a staged deployment).
    pub fn to(kind: PolicyKind, source: impl Into<PathBuf>, destination: impl Into<PathBuf>) -> Self {
        PolicyInput {
            kind,
            source: source.into(),
            destination: destination.into(),
            live: None,
        }
    }

    /// Compare against this path instead of resolving the host chain (the narrowing guard reads
    /// the EFFECTIVE table, which may be an `/etc`-resident one while the write lands in the
    /// config dir).
    pub fn with_live(mut self, live: impl Into<PathBuf>) -> Self {
        self.live = Some(live.into());
        self
    }

    /// The table in force that the narrowing guard must read: the explicit live path, else the
    /// host chain's first existing path (only when the destination IS the host path), else the
    /// destination itself.
    pub fn live_path(&self) -> PathBuf {
        if let Some(live) = &self.live {
            return live.clone();
        }
        let chain = self.kind.paths();
        if chain.first() == Some(&self.destination) {
            chain
                .iter()
                .find(|p| p.exists())
                .cloned()
                .unwrap_or_else(|| self.destination.clone())
        } else {
            self.destination.clone()
        }
    }

    /// Does this apply write one of the paths the live hook reads?
    pub fn is_live(&self) -> bool {
        self.kind
            .paths()
            .iter()
            .any(|p| p == &self.destination || p == &self.live_path())
    }
}

/// What the apply is allowed to do.
#[derive(Clone, Debug, Default)]
pub struct ApplyOptions {
    /// Validate and report, write nothing.
    pub dry_run: bool,
    /// Allow a remote-build table to drop a host the live policy names.
    pub allow_narrow: bool,
    /// Allow the DOCUMENTATION placement policy to be installed. It is refused by default: on a
    /// recognised workstation the hook treats it as closed, so installing it would stop every
    /// placement rather than widen one.
    pub allow_documentation: bool,
    /// Where the receipt is written (atomically). When absent the receipt is only printed.
    pub record: Option<PathBuf>,
}

/// What happened to one table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableReceipt {
    pub kind: &'static str,
    pub source: String,
    pub destination: String,
    /// The destination's hash before the apply (`None` when it did not exist).
    pub before_sha256: Option<String>,
    pub after_sha256: String,
    pub changed: bool,
    pub diff: String,
}

/// The receipt of one apply: what the command measured, written to the item's record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub dry_run: bool,
    pub applied: bool,
    pub tables: Vec<TableReceipt>,
}

impl Receipt {
    /// The receipt as JSON (no external serializer: the shape is fixed and every string is escaped).
    pub fn to_json(&self) -> String {
        let tables: Vec<String> = self
            .tables
            .iter()
            .map(|t| {
                format!(
                    "{{\"kind\":{},\"source\":{},\"destination\":{},\"before_sha256\":{},\"after_sha256\":{},\"changed\":{},\"diff\":{}}}",
                    quote(t.kind),
                    quote(&t.source),
                    quote(&t.destination),
                    match &t.before_sha256 {
                        Some(h) => quote(h),
                        None => "null".to_string(),
                    },
                    quote(&t.after_sha256),
                    t.changed,
                    quote(&t.diff)
                )
            })
            .collect();
        format!(
            "{{\"command\":\"telos-hook policy apply\",\"dry_run\":{},\"applied\":{},\"tables\":[{}]}}",
            self.dry_run,
            self.applied,
            tables.join(",")
        )
    }

    /// A short human summary (the hashes and where the diff is).
    pub fn render(&self) -> String {
        let mut out = String::new();
        for t in &self.tables {
            out.push_str(&format!(
                "{}: {} -> {}{}\n",
                t.kind,
                t.before_sha256.as_deref().unwrap_or("(absent)"),
                t.after_sha256,
                if t.changed { " (changed)" } else { " (unchanged)" }
            ));
        }
        out.push_str(if self.dry_run {
            "dry run: nothing was written\n"
        } else if self.applied {
            "applied\n"
        } else {
            "nothing to apply\n"
        });
        out
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// SHA-256 of bytes, lowercase hex.
pub fn sha256(bytes: &[u8]) -> String {
    to_hex(&digest_sha256(bytes))
}

/// Validate one table completely, with the parser the hook itself uses.
///
/// `Err` names the table and the row's defect; the caller refuses the whole apply rather than the
/// row, because a policy is judged as a set (a forbidden list with one row missing is not a policy
/// with one row fewer, it is a different policy).
pub fn validate(kind: PolicyKind, text: &str) -> Result<(), String> {
    match kind {
        PolicyKind::Placement => {
            let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
            Placement::parse(leaked, PolicySource::Private)
                .map(|_| ())
                .map_err(|e| format!("placement table: {e}"))
        }
        PolicyKind::RemoteBuild => {
            let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
            RemoteBuild::parse(leaked, RemoteBuildSource::Default)
                .map(|_| ())
                .map_err(|e| format!("remote-build table: {e}"))
        }
    }
}

/// A network as `a.b.c.d/len` (for a narrowing message).
fn cidr(net: ([u8; 4], u8)) -> String {
    let ([a, b, c, d], len) = net;
    format!("{a}.{b}.{c}.{d}/{len}")
}

/// Does `outer` contain every address of `inner`? Prefix length first, then the shared bits.
fn prefix_covers(outer: ([u8; 4], u8), inner: ([u8; 4], u8)) -> bool {
    if outer.1 > inner.1 {
        return false;
    }
    let (oa, ia) = (u32::from_be_bytes(outer.0), u32::from_be_bytes(inner.0));
    let bits = outer.1 as u32;
    let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
    (oa & mask) == (ia & mask)
}

/// A VLAN value that forbids nothing (the policy's sentinel when no VLAN is forbidden).
fn no_vlan(vlan: u16) -> bool {
    vlan == 0 || vlan == 4095 || vlan == u16::MAX
}

/// Every way the new placement table is NARROWER than the live one: a segment that shrank or
/// went away, a new forbidden network/bridge/VLAN, a new Webfold guest marker, or a guest id
/// that stopped being exempt. A widening returns an empty list.
fn placement_narrowing(old: &Placement, new: &Placement) -> Vec<String> {
    let mut out = Vec::new();
    for segment in old.0.segments {
        match new.0.segments.iter().find(|s| s.name == segment.name) {
            None => out.push(format!("drops the live segment `{}` ({})", segment.name, cidr(segment.net))),
            Some(next) => {
                if !prefix_covers(next.net, segment.net) {
                    out.push(format!(
                        "the segment `{}` narrows from {} to {}",
                        segment.name,
                        cidr(segment.net),
                        cidr(next.net)
                    ));
                }
                if next.vlan != segment.vlan {
                    out.push(format!(
                        "the segment `{}` moves from VLAN {} to VLAN {}",
                        segment.name, segment.vlan, next.vlan
                    ));
                }
            }
        }
        for forbidden in new.0.forbidden {
            if prefix_covers(forbidden.net, segment.net) {
                out.push(format!(
                    "the live segment `{}` ({}) falls inside the new forbidden network {}",
                    segment.name,
                    cidr(segment.net),
                    cidr(forbidden.net)
                ));
            }
        }
    }
    for forbidden in new.0.forbidden {
        if !old.0.forbidden.iter().any(|f| f.net == forbidden.net) {
            out.push(format!("adds the forbidden network {}", cidr(forbidden.net)));
        }
    }
    for bridge in new.0.forbidden_bridges {
        if !old.0.forbidden_bridges.contains(bridge) {
            out.push(format!("adds the forbidden bridge {bridge}"));
        }
    }
    if new.0.forbidden_vlan != old.0.forbidden_vlan && !no_vlan(new.0.forbidden_vlan) {
        out.push(format!(
            "forbids VLAN {} (the live table forbids {})",
            new.0.forbidden_vlan, old.0.forbidden_vlan
        ));
    }
    for prefix in new.0.guest_prefixes {
        if !old.0.guest_prefixes.contains(prefix) {
            out.push(format!("marks the new guest prefix `{prefix}` as Webfold's"));
        }
    }
    for name in new.0.guest_names {
        if !old.0.guest_names.contains(name) {
            out.push(format!("marks the new guest name `{name}` as Webfold's"));
        }
    }
    for id in old.0.known_non_webfold_vmids {
        if !new.0.known_non_webfold_vmids.contains(id) {
            out.push(format!("drops the non-Webfold guest id {id}"));
        }
    }
    out
}

/// Every way the new remote-build table is NARROWER than the live one: a host it drops, or a
/// mode that goes from advisory to strict. A widening returns an empty list.
fn remote_narrowing(old: &RemoteBuild, new: &RemoteBuild) -> Vec<String> {
    let mut out = Vec::new();
    let lost: Vec<&str> = old
        .builders()
        .iter()
        .filter(|b| !new.builders().contains(b))
        .copied()
        .collect();
    if !lost.is_empty() {
        out.push(format!("drops {} remote-builder host(s) the live policy names ({}); the count is stated, not the hosts, in a public message", lost.len(), lost.len()));
    }
    if old.mode() == owner_floor::RemoteBuildMode::Advisory
        && new.mode() == owner_floor::RemoteBuildMode::Strict
    {
        out.push("turns the mode from advisory to strict".to_string());
    }
    out
}

/// Read a live policy: `Ok(None)` only when it is ABSENT. An existing but unreadable destination
/// is an error, never treated as absent (that would silently skip the narrowing guard).
fn read_live(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!(
            "the live policy {} exists but cannot be read ({e}): refusing rather than treating it as absent",
            path.display()
        )),
    }
}

/// Who is asking to write the LIVE policy. The apply is owner-only: an agent process can hold the
/// owner's uid, so the uid is not the proof. The proof is an interactive terminal, no agent-session
/// environment, and a confirmation phrase derived from the tables being applied and typed at that
/// terminal - an agent's non-interactive tool call has no terminal to type at.
#[derive(Clone, Debug, Default)]
pub struct Authority {
    /// stdin and stderr are terminals.
    pub interactive: bool,
    /// The first agent-session variable set in this process, if any.
    pub agent_session: Option<String>,
    /// What was typed at the terminal (the expected phrase when the owner confirmed).
    pub confirmation: Option<String>,
}

/// The agent-session variables a live apply refuses. An agent runtime sets at least one; the
/// owner's own shell sets none.
pub const AGENT_SESSION_VARS: &[&str] = &[
    "TELOS_SESSION_ID",
    "PI_SESSION_ID",
    "CLAUDE_SESSION_ID",
    "CODEX_SESSION_ID",
];

impl Authority {
    /// The authority of this process. The confirmation is filled by the caller after the plan is
    /// known (it is derived from the tables' after hashes).
    pub fn from_process() -> Self {
        Authority {
            interactive: interactive_terminal(),
            agent_session: AGENT_SESSION_VARS
                .iter()
                .find(|v| std::env::var(v).map(|s| !s.trim().is_empty()).unwrap_or(false))
                .map(|v| v.to_string()),
            confirmation: None,
        }
    }
}

/// Is this process on the owner's terminal? Production reads the process's own stdin and
/// stderr. A test cannot hold a controlling tty, so `cfg(test)` lets one say it is; the read
/// below is the path [`Authority::from_process`] runs in production.
fn interactive_terminal() -> bool {
    #[cfg(test)]
    if let Some(forced) = TEST_INTERACTIVE.with(|cell| *cell.borrow()) {
        return forced;
    }
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

#[cfg(test)]
thread_local! {
    /// The controlling-tty stand-in: `Some(true)`/`Some(false)` force the terminal read,
    /// `None` lets the process's own stdin/stderr answer (not a tty, under `cargo test`).
    static TEST_INTERACTIVE: std::cell::RefCell<Option<bool>> =
        const { std::cell::RefCell::new(None) };
    /// The line the owner typed, standing in for `/dev/tty`.
    static TEST_TTY_LINE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// The phrase the owner types to confirm: the kind and the first 12 hex of each table's AFTER hash,
/// so it names exactly the bytes that will be installed and cannot be prepared before the plan is.
pub fn confirmation_phrase(tables: &[(PolicyKind, String)]) -> String {
    let mut parts: Vec<String> = tables
        .iter()
        .map(|(kind, hash)| format!("{}:{}", kind.as_str(), &hash[..hash.len().min(12)]))
        .collect();
    parts.sort();
    format!("apply {}", parts.join(" "))
}

/// Check the authority a LIVE apply needs. The refusal names what is missing, never a secret.
pub fn check_authority(phrase: &str, authority: &Authority) -> Result<(), String> {
    if let Some(var) = &authority.agent_session {
        return Err(format!(
            "this is a live policy apply and it is running inside an agent session ({var} is set): the apply writes the owner-placed floor, so it is the owner's (or SRE acting for the owner) and an agent may not run it. Nothing was written. Run it from the owner's interactive shell."
        ));
    }
    if !authority.interactive {
        return Err("this is a live policy apply and there is no interactive terminal (stdin and stderr must be a tty): an automated or piped invocation is not the owner's authority. Nothing was written.".to_string());
    }
    match authority.confirmation.as_deref() {
        Some(typed) if typed == phrase => Ok(()),
        Some(_) => Err(format!(
            "the confirmation did not match. Nothing was written. Expected exactly: {phrase}"
        )),
        None => Err(format!(
            "no confirmation was given. Nothing was written. Expected exactly: {phrase}"
        )),
    }
}

/// Ask the owner at the controlling terminal. Returns `None` when there is no terminal to ask at.
pub fn read_tty_confirmation(phrase: &str) -> Option<String> {
    let line = read_tty_line(phrase)?;
    Some(line.trim().to_string())
}

/// Open the controlling terminal, show the prompt and read the owner's typed line. A test
/// cannot open `/dev/tty`, so `cfg(test)` lets the typed line stand in; the prompt, the read
/// and the trim stay in the real path.
fn read_tty_line(phrase: &str) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    #[cfg(test)]
    if let Some(line) = TEST_TTY_LINE.with(|cell| cell.borrow_mut().take()) {
        return Some(line);
    }
    let mut tty = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    write!(
        tty,
        "\nThis writes the LIVE owner-floor policy.\nType exactly `{phrase}` to apply, anything else to cancel: "
    )
    .ok()?;
    tty.flush().ok()?;
    let mut line = String::new();
    BufReader::new(tty).read_line(&mut line).ok()?;
    Some(line)
}

/// A full-line unified diff (`---`/`+++` and `-`/`+`/space` lines), from an LCS so unchanged lines
/// stay in place. A table is small; a huge input falls back to a note rather than a quadratic blow-up.
pub fn unified_diff(old: &str, new: &str, old_label: &str, new_label: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut out = format!("--- {old_label}\n+++ {new_label}\n");
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        out.push_str("(diff omitted: the table is too large for an in-process LCS)\n");
        return out;
    }
    let (n, m) = (a.len(), b.len());
    let width = m + 1;
    let mut dp = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * width + j] = if a[i] == b[j] {
                dp[(i + 1) * width + j + 1] + 1
            } else {
                dp[(i + 1) * width + j].max(dp[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push_str(&format!(" {}\n", a[i]));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * width + j] >= dp[i * width + j + 1] {
            out.push_str(&format!("-{}\n", a[i]));
            i += 1;
        } else {
            out.push_str(&format!("+{}\n", b[j]));
            j += 1;
        }
    }
    while i < n {
        out.push_str(&format!("-{}\n", a[i]));
        i += 1;
    }
    while j < m {
        out.push_str(&format!("+{}\n", b[j]));
        j += 1;
    }
    out
}

/// A fault a test injects. The public apply passes [`Fault::default`].
#[derive(Clone, Copy, Debug, Default)]
struct Fault {
    /// Make the rename at this position fail (after the earlier ones succeeded).
    fail_rename_after: Option<usize>,
    /// Make the rollback report a failure without writing (to test the reporting path).
    fail_restore: bool,
}

/// Validate the whole set and install it atomically, recording the before/after hashes and the diff.
///
/// A LIVE apply (one that writes a path the hook reads) additionally needs the owner's authority:
/// see [`Authority`] and [`check_authority`]. The confirmation phrase is derived from the tables
/// being applied and is asked for at the controlling terminal.
pub fn apply(inputs: &[PolicyInput], options: &ApplyOptions) -> Result<Receipt, String> {
    apply_with(
        inputs,
        options,
        Fault::default(),
        &Authority::from_process(),
        &read_tty_confirmation,
    )
}

fn apply_with(
    inputs: &[PolicyInput],
    options: &ApplyOptions,
    fault: Fault,
    authority: &Authority,
    confirm: &dyn Fn(&str) -> Option<String>,
) -> Result<Receipt, String> {
    if inputs.is_empty() {
        return Err("no policy tables given".to_string());
    }
    // 1. Read and validate everything BEFORE touching a destination.
    let mut errors = Vec::new();
    let mut prepared: Vec<(PolicyInput, String)> = Vec::new();
    for input in inputs {
        match fs::read_to_string(&input.source) {
            Ok(text) => match validate(input.kind, &text) {
                Ok(()) => prepared.push((input.clone(), text)),
                Err(e) => errors.push(format!("{}: {e}", input.source.display())),
            },
            Err(e) => errors.push(format!("{}: cannot be read: {e}", input.source.display())),
        }
    }
    if !errors.is_empty() {
        return Err(format!(
            "the apply is refused as a whole ({} invalid table row{}); nothing was written:\n{}",
            errors.len(),
            if errors.len() == 1 { "" } else { "s" },
            errors.join("\n")
        ));
    }

    // 2. Read the table IN FORCE (the effective path, not just the destination) and check the
    //    policies that must not be installed silently.
    //    `live_originals` is what the narrowing guard and the receipt see; `dest_originals` is
    //    what a rollback restores - they differ when the live table is an /etc-resident one and
    //    the write lands in the config dir.
    let mut live_originals: Vec<Option<Vec<u8>>> = Vec::new();
    let mut dest_originals: Vec<Option<Vec<u8>>> = Vec::new();
    for (input, text) in &prepared {
        let live_path = input.live_path();
        for path in [&input.destination, &live_path] {
            if path
                .symlink_metadata()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                return Err(format!(
                    "{} is a SYMLINK: an owner-placed policy is a real file, and the apply refuses to write through a link. nothing was written",
                    path.display()
                ));
            }
        }
        let dest_original = read_live(&input.destination)?;
        let live_original = if live_path == input.destination {
            dest_original.clone()
        } else {
            read_live(&live_path)?
        };

        if input.kind == PolicyKind::Placement {
            let new_placement = {
                let leaked: &'static str = Box::leak(text.clone().into_boxed_str());
                Placement::parse(leaked, PolicySource::Private).ok()
            };
            if !options.allow_documentation
                && new_placement
                    .as_ref()
                    .map(|p| p.same_map(&owner_floor::documentation()))
                    .unwrap_or(false)
            {
                return Err("this placement table is the DOCUMENTATION policy (invented vectors): on a recognised workstation the hook treats it as closed, so applying it would stop every placement. nothing was written. pass --allow-documentation only for a deliberate documentation install".to_string());
            }
            if !options.allow_narrow {
                if let Some(bytes) = &live_original {
                    let live = std::str::from_utf8(bytes).unwrap_or("");
                    let old = {
                        let leaked: &'static str = Box::leak(live.to_string().into_boxed_str());
                        Placement::parse(leaked, PolicySource::Host("the live table")).ok()
                    };
                    match (old, new_placement) {
                        (Some(old), Some(new)) => {
                            let narrowing = placement_narrowing(&old, &new);
                            if !narrowing.is_empty() {
                                return Err(format!(
                                    "the new placement table NARROWS the floor ({}); nothing was written. pass --allow-narrow only when this is the reviewed change:\n  - {}",
                                    narrowing.len(),
                                    narrowing.join("\n  - ")
                                ));
                            }
                        }
                        _ => {
                            return Err(format!(
                                "the live placement table at {} does not parse, so the narrowing guard cannot compare it; nothing was written. pass --allow-narrow to replace it deliberately",
                                live_path.display()
                            ))
                        }
                    }
                }
            }
        }
        if input.kind == PolicyKind::RemoteBuild && !options.allow_narrow {
            if let Some(bytes) = &live_original {
                let live = std::str::from_utf8(bytes).unwrap_or("");
                let old = {
                    let leaked: &'static str = Box::leak(live.to_string().into_boxed_str());
                    RemoteBuild::parse(leaked, RemoteBuildSource::Default).ok()
                };
                let new = {
                    let leaked: &'static str = Box::leak(text.clone().into_boxed_str());
                    RemoteBuild::parse(leaked, RemoteBuildSource::Default).ok()
                };
                match (old, new) {
                    (Some(old), Some(new)) => {
                        let narrowing = remote_narrowing(&old, &new);
                        if !narrowing.is_empty() {
                            return Err(format!(
                                "the new remote-build table NARROWS the floor ({}); nothing was written. pass --allow-narrow only when this is the reviewed change:\n  - {}",
                                narrowing.len(),
                                narrowing.join("\n  - ")
                            ));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "the live remote-build table at {} does not parse, so the narrowing guard cannot compare it; nothing was written. pass --allow-narrow to replace it deliberately",
                            live_path.display()
                        ))
                    }
                }
            }
        }
        live_originals.push(live_original);
        dest_originals.push(dest_original);
    }

    let any_change = prepared
        .iter()
        .zip(&live_originals)
        .any(|((_, text), original)| original.as_deref() != Some(text.as_bytes()));

    // 3. A LIVE apply is owner-only, by construction: see `check_authority`.
    if any_change && !options.dry_run && prepared.iter().any(|(i, _)| i.is_live()) {
        let tables: Vec<(PolicyKind, String)> = prepared
            .iter()
            .map(|(i, t)| (i.kind, sha256(t.as_bytes())))
            .collect();
        let phrase = confirmation_phrase(&tables);
        let mut auth = authority.clone();
        // Refuse the agent shape BEFORE asking anything: never prompt from an agent session.
        if auth.agent_session.is_some() || !auth.interactive {
            check_authority(&phrase, &auth)?;
        }
        auth.confirmation = confirm(&phrase);
        check_authority(&phrase, &auth)?;
    }

    // 4. Stage every changed table beside its destination, created with its final mode.
    let mut staged: Vec<(usize, PathBuf)> = Vec::new();
    for (index, ((input, text), original)) in prepared.iter().zip(&live_originals).enumerate() {
        if original.as_deref() == Some(text.as_bytes()) {
            continue; // unchanged: never rewrite what already holds the reviewed bytes
        }
        let file_name = input
            .destination
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "policy".to_string());
        let temp = input.destination.with_file_name(format!(
            ".{file_name}.telos-apply-{}-{index}.tmp",
            std::process::id()
        ));
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = input.destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut open = fs::OpenOptions::new();
            open.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open.mode(0o600);
            }
            let mut f = open.open(&temp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        match result {
            Ok(()) => staged.push((index, temp)),
            Err(e) => {
                for (_, t) in &staged {
                    let _ = fs::remove_file(t);
                }
                let _ = fs::remove_file(&temp);
                return Err(format!(
                    "could not stage {} beside {}: {e}. nothing was written",
                    input.source.display(),
                    input.destination.display()
                ));
            }
        }
    }

    if options.dry_run {
        for (_, t) in &staged {
            let _ = fs::remove_file(t);
        }
        return Ok(receipt(&prepared, &live_originals, true, false));
    }

    // 5. Rename each staged table over its destination; on any failure restore every one already
    //    renamed, so the policy set is all-old or all-new and never half-applied.
    let mut renamed: Vec<usize> = Vec::new();
    for (position, (index, temp)) in staged.iter().enumerate() {
        if fault.fail_rename_after == Some(position) {
            let rollback = restore(&prepared, &dest_originals, &renamed, fault.fail_restore);
            for (_, t) in staged.iter().skip(position) {
                let _ = fs::remove_file(t);
            }
            return Err(format!(
                "simulated rename failure at {}; rollback: {}",
                prepared[*index].0.destination.display(),
                rollback.join("; ")
            ));
        }
        match fs::rename(temp, &prepared[*index].0.destination) {
            Ok(()) => renamed.push(*index),
            Err(e) => {
                let rollback = restore(&prepared, &dest_originals, &renamed, fault.fail_restore);
                for (_, t) in staged.iter().skip(position) {
                    let _ = fs::remove_file(t);
                }
                return Err(format!(
                    "could not install {}: {e}. rollback: {}",
                    prepared[*index].0.destination.display(),
                    rollback.join("; ")
                ));
            }
        }
    }
    // The renames are durable only after their directories are synced.
    for (input, _) in &prepared {
        if let Some(parent) = input.destination.parent() {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }

    let receipt = receipt(&prepared, &live_originals, false, !renamed.is_empty());
    if let Some(record) = &options.record {
        write_record(record, &receipt.to_json())?;
    }
    Ok(receipt)
}

/// Put every renamed destination back as it was (or remove it when it did not exist), and REPORT
/// each outcome: a rollback that fails is never silent, because it leaves a mixed policy set.
fn restore(
    prepared: &[(PolicyInput, String)],
    originals: &[Option<Vec<u8>>],
    renamed: &[usize],
    force_fail: bool,
) -> Vec<String> {
    let mut report = Vec::new();
    for index in renamed.iter().rev() {
        let destination = &prepared[*index].0.destination;
        if force_fail {
            report.push(format!(
                "NOT restored {}: (injected failure) it still holds the NEW table",
                destination.display()
            ));
            continue;
        }
        match &originals[*index] {
            Some(bytes) => {
                let temp = destination.with_file_name(format!(
                    ".{}.telos-apply-restore-{}-{index}.tmp",
                    destination
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "policy".to_string()),
                    std::process::id()
                ));
                let result = (|| -> std::io::Result<()> {
                    let mut f = fs::File::create(&temp)?;
                    f.write_all(bytes)?;
                    f.sync_all()?;
                    fs::rename(&temp, destination)
                })();
                match result {
                    Ok(()) => report.push(format!("restored {}", destination.display())),
                    Err(e) => {
                        let _ = fs::remove_file(&temp);
                        report.push(format!(
                            "NOT restored {}: {e}; it still holds the NEW table",
                            destination.display()
                        ));
                    }
                }
            }
            None => match fs::remove_file(destination) {
                Ok(()) => report.push(format!("removed {}", destination.display())),
                Err(e) => report.push(format!(
                    "NOT removed {}: {e}; it still holds the NEW table",
                    destination.display()
                )),
            },
        }
    }
    report
}

fn receipt(
    prepared: &[(PolicyInput, String)],
    originals: &[Option<Vec<u8>>],
    dry_run: bool,
    applied: bool,
) -> Receipt {
    let tables = prepared
        .iter()
        .zip(originals)
        .map(|((input, text), original)| {
            let before_sha256 = original.as_ref().map(|b| sha256(b));
            let after_sha256 = sha256(text.as_bytes());
            let changed = original.as_deref() != Some(text.as_bytes());
            let diff = if changed {
                unified_diff(
                    &original
                        .as_ref()
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                        .unwrap_or_default(),
                    text,
                    &format!("{} (before)", input.destination.display()),
                    &format!("{} (after)", input.destination.display()),
                )
            } else {
                String::new()
            };
            TableReceipt {
                kind: input.kind.as_str(),
                source: input.source.display().to_string(),
                destination: input.destination.display().to_string(),
                before_sha256,
                after_sha256,
                changed,
                diff,
            }
        })
        .collect();
    Receipt {
        dry_run,
        applied,
        tables,
    }
}

/// Write the receipt beside its destination and rename it into place: a receipt is never partial.
fn write_record(path: &Path, json: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let temp = path.with_file_name(format!(
        ".{}.telos-apply-record-{}.tmp",
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "receipt".to_string()),
        std::process::id()
    ));
    let result = (|| -> std::io::Result<()> {
        let mut open = fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let mut f = open.open(&temp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
        fs::rename(&temp, path)
    })();
    match result {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&temp);
            Err(format!("the policy was applied but the receipt at {} could not be written: {e}", path.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACEMENT_OLD: &str = r#"{
  "policy": "placement",
  "forbidden": [{ "label": "n1", "net": "192.0.2.0/24" }],
  "forbidden_bridges": ["vmbr9"],
  "forbidden_vlan": 58,
  "segments": [{ "name": "staging", "vlan": 362, "net": "198.51.100.0/24" }],
  "known_non_webfold_vmids": ["204"],
  "guest_prefixes": ["doc-"],
  "guest_names": ["alphaone"]
}"#;

    const PLACEMENT_NEW: &str = r#"{
  "policy": "placement",
  "forbidden": [{ "label": "n1", "net": "192.0.2.0/24" }],
  "forbidden_bridges": ["vmbr9"],
  "forbidden_vlan": 58,
  "segments": [
    { "name": "staging", "vlan": 362, "net": "198.51.100.0/24" },
    { "name": "bench", "vlan": 63, "net": "203.0.113.0/24" }
  ],
  "known_non_webfold_vmids": ["204"],
  "guest_prefixes": ["doc-"],
  "guest_names": ["alphaone"]
}"#;

    const PLACEMENT_BAD: &str = r#"{
  "policy": "placement",
  "forbidden": [],
  "forbidden_bridges": [],
  "forbidden_vlan": 1,
  "segments": [{ "name": "broken", "vlan": 2, "net": "not-a-network" }],
  "known_non_webfold_vmids": [],
  "guest_prefixes": [],
  "guest_names": []
}"#;

    const REMOTE_OLD: &str = r#"{"policy":"remote-build","owner":"Owner","mode":"strict","remote_builders":["192.0.2.10","192.0.2.11"]}"#;
    const REMOTE_NEW: &str = r#"{"policy":"remote-build","owner":"Owner","mode":"strict","remote_builders":["192.0.2.10","192.0.2.11","192.0.2.12"]}"#;
    const REMOTE_NARROW: &str = r#"{"policy":"remote-build","owner":"Owner","mode":"strict","remote_builders":["192.0.2.10"]}"#;

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, text).unwrap();
        p
    }

    fn inputs(dir: &Path, placement: &str, remote: &str) -> Vec<PolicyInput> {
        vec![
            PolicyInput::to(
                PolicyKind::Placement,
                write(dir, "placement.src.json", placement),
                dir.join("live/placement-policy.json"),
            ),
            PolicyInput::to(
                PolicyKind::RemoteBuild,
                write(dir, "remote.src.json", remote),
                dir.join("live/remote-build-policy.json"),
            ),
        ]
    }

    #[test]
    fn one_invalid_row_refuses_the_whole_apply() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let inputs = inputs(dir.path(), PLACEMENT_BAD, REMOTE_NEW);
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("refused as a whole"), "{err}");
        // Neither destination moved: the valid remote table was not applied either.
        assert_eq!(fs::read_to_string(dir.path().join("live/placement-policy.json")).unwrap(), PLACEMENT_OLD);
        assert_eq!(fs::read_to_string(dir.path().join("live/remote-build-policy.json")).unwrap(), REMOTE_OLD);
        // And no staging file was left behind.
        let leftovers: Vec<_> = fs::read_dir(dir.path().join("live"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains("telos-apply"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn a_failed_rename_restores_every_destination_already_renamed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        // The first rename succeeds, the second is made to fail.
        let fault = Fault {
            fail_rename_after: Some(1),
            fail_restore: false,
        };
        let err = apply_with(
            &inputs,
            &ApplyOptions::default(),
            fault,
            &Authority::default(),
            &|_| None,
        )
        .unwrap_err();
        assert!(err.contains("restored"), "{err}");
        assert_eq!(fs::read_to_string(dir.path().join("live/placement-policy.json")).unwrap(), PLACEMENT_OLD);
        assert_eq!(fs::read_to_string(dir.path().join("live/remote-build-policy.json")).unwrap(), REMOTE_OLD);
    }

    #[test]
    fn the_receipt_carries_both_hashes_and_the_diff() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let record = dir.path().join("receipt.json");
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        let receipt = apply(
            &inputs,
            &ApplyOptions {
                record: Some(record.clone()),
                ..ApplyOptions::default()
            },
        )
        .unwrap();
        assert!(receipt.applied);
        let placement = &receipt.tables[0];
        assert_eq!(placement.before_sha256.as_deref(), Some(sha256(PLACEMENT_OLD.as_bytes()).as_str()));
        assert_eq!(placement.after_sha256, sha256(PLACEMENT_NEW.as_bytes()));
        assert!(placement.changed);
        assert!(
            placement
                .diff
                .lines()
                .any(|l| l.starts_with('+') && l.contains("\"bench\"")),
            "{}",
            placement.diff
        );
        let written = fs::read_to_string(&record).unwrap();
        assert!(written.contains(&placement.after_sha256));
        assert!(written.contains("before_sha256"));
    }

    #[test]
    fn a_narrower_remote_build_table_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let inputs = vec![PolicyInput::to(
            PolicyKind::RemoteBuild,
            write(dir.path(), "r.json", REMOTE_NARROW),
            dir.path().join("live/remote-build-policy.json"),
        )];
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("NARROWS"), "{err}");
        assert_eq!(fs::read_to_string(dir.path().join("live/remote-build-policy.json")).unwrap(), REMOTE_OLD);
        // The reviewed narrowing is allowed when it is named.
        apply(
            &inputs,
            &ApplyOptions {
                allow_narrow: true,
                ..ApplyOptions::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn applying_the_same_table_twice_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        let first = apply(&inputs, &ApplyOptions::default()).unwrap();
        assert!(first.applied);
        let second = apply(&inputs, &ApplyOptions::default()).unwrap();
        assert!(!second.applied);
        assert!(second.tables.iter().all(|t| !t.changed && t.diff.is_empty()));
    }

    #[test]
    fn a_dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        let receipt = apply(
            &inputs,
            &ApplyOptions {
                dry_run: true,
                ..ApplyOptions::default()
            },
        )
        .unwrap();
        assert!(receipt.dry_run && !receipt.applied);
        assert_eq!(fs::read_to_string(dir.path().join("live/placement-policy.json")).unwrap(), PLACEMENT_OLD);
        assert_eq!(fs::read_to_string(dir.path().join("live/remote-build-policy.json")).unwrap(), REMOTE_OLD);
    }

    #[test]
    fn the_documentation_placement_policy_is_refused_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = vec![PolicyInput::to(
            PolicyKind::Placement,
            write(dir.path(), "doc.json", owner_floor::documentation_policy_json()),
            dir.path().join("live/placement-policy.json"),
        )];
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("DOCUMENTATION"), "{err}");
        assert!(!dir.path().join("live/placement-policy.json").exists());
    }

    #[test]
    fn a_malformed_row_is_named_before_anything_is_staged() {
        assert!(validate(PolicyKind::Placement, PLACEMENT_OLD).is_ok());
        let err = validate(PolicyKind::Placement, PLACEMENT_BAD).unwrap_err();
        assert!(err.contains("placement table"), "{err}");
        assert!(validate(PolicyKind::RemoteBuild, REMOTE_OLD).is_ok());
        let err = validate(PolicyKind::RemoteBuild, r#"{"policy":"remote-build","owner":"O","mode":"sometimes"}"#).unwrap_err();
        assert!(err.contains("remote-build table"), "{err}");
    }

    #[test]
    fn a_same_name_segment_that_shrinks_is_a_narrowing() {
        // The reviewer's probe: same segment NAME, /24 -> /25. A name-only guard passes it.
        let narrower = PLACEMENT_OLD.replace("198.51.100.0/24", "198.51.100.0/25");
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        let inputs = vec![PolicyInput::to(
            PolicyKind::Placement,
            write(dir.path(), "p.json", &narrower),
            dir.path().join("live/placement-policy.json"),
        )];
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("NARROWS"), "{err}");
        assert!(err.contains("198.51.100.0/25"), "{err}");
        assert_eq!(
            fs::read_to_string(dir.path().join("live/placement-policy.json")).unwrap(),
            PLACEMENT_OLD
        );
    }

    #[test]
    fn the_guard_reads_the_effective_table_not_just_the_destination() {
        // The /etc-resident case: the config-dir destination is ABSENT, the live table is elsewhere.
        // A destination-only guard would see "absent" and skip the narrowing check.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        let etc_like = write(
            dir.path(),
            "etc-placement.json",
            &PLACEMENT_OLD.replace("198.51.100.0/24", "198.51.100.0/23"),
        );
        let narrower = PLACEMENT_OLD.replace("198.51.100.0/24", "198.51.100.0/25");
        let inputs = vec![PolicyInput::to(
            PolicyKind::Placement,
            write(dir.path(), "p.json", &narrower),
            dir.path().join("live/placement-policy.json"),
        )
        .with_live(&etc_like)];
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("NARROWS"), "{err}");
        assert!(!dir.path().join("live/placement-policy.json").exists());
    }

    #[test]
    fn an_unreadable_live_destination_refuses_loudly_instead_of_looking_absent() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("live-placement.json");
        fs::create_dir_all(&destination).unwrap(); // a directory: exists, cannot be read as a file
        let inputs = vec![PolicyInput::to(
            PolicyKind::Placement,
            write(dir.path(), "p.json", PLACEMENT_NEW),
            &destination,
        )];
        let err = apply(&inputs, &ApplyOptions::default()).unwrap_err();
        assert!(err.contains("cannot be read"), "{err}");
        assert!(err.contains("refusing rather than treating it as absent"), "{err}");
    }

    #[test]
    fn a_rollback_failure_is_reported_with_the_post_failure_state() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        fs::write(dir.path().join("live/placement-policy.json"), PLACEMENT_OLD).unwrap();
        fs::write(dir.path().join("live/remote-build-policy.json"), REMOTE_OLD).unwrap();
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        let fault = Fault {
            fail_rename_after: Some(1),
            fail_restore: true,
        };
        let err = apply_with(
            &inputs,
            &ApplyOptions::default(),
            fault,
            &Authority::default(),
            &|_| None,
        )
        .unwrap_err();
        assert!(err.contains("rollback:"), "{err}");
        assert!(err.contains("NOT restored"), "{err}");
        assert!(err.contains("still holds the NEW table"), "{err}");
    }

    #[test]
    fn an_agent_shaped_authority_is_refused_for_a_live_apply() {
        let phrase = confirmation_phrase(&[(PolicyKind::Placement, sha256(b"x"))]);
        // The agent process shape: a session id is set, even with a matching confirmation.
        let agent = Authority {
            interactive: true,
            agent_session: Some("PI_SESSION_ID".to_string()),
            confirmation: Some(phrase.clone()),
        };
        let err = check_authority(&phrase, &agent).unwrap_err();
        assert!(err.contains("agent session"), "{err}");
        assert!(err.contains("PI_SESSION_ID"), "{err}");
        // Non-interactive (the tool-call shape) is refused even without a session id.
        let piped = Authority {
            interactive: false,
            agent_session: None,
            confirmation: Some(phrase.clone()),
        };
        assert!(check_authority(&phrase, &piped).is_err());
        // The owner shape: an interactive terminal and the phrase that names the bytes.
        let owner = Authority {
            interactive: true,
            agent_session: None,
            confirmation: Some(phrase.clone()),
        };
        assert!(check_authority(&phrase, &owner).is_ok());
        // A stale or guessed confirmation is refused.
        let wrong = Authority {
            interactive: true,
            agent_session: None,
            confirmation: Some("apply".to_string()),
        };
        assert!(check_authority(&phrase, &wrong).is_err());
    }

    #[test]
    fn s4_the_owner_applies_and_the_lane_is_refused() {
        // The same table, the same destination, two authorities. This is the reviewed path's own
        // function (`policy apply` is the CLI over it), with the live path named so the apply is
        // a LIVE one - the path the hook reads - while the write lands in a scratch directory.
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("live/placement-policy.json");
        let source = write(dir.path(), "placement.src.json", PLACEMENT_NEW);
        let mut input = PolicyInput::to(PolicyKind::Placement, source.clone(), dest.clone());
        input.live = Some(PolicyKind::Placement.paths()[0].clone());
        let inputs = [input];
        let options = ApplyOptions {
            allow_narrow: true,
            ..ApplyOptions::default()
        };
        // The owner's shape: an interactive terminal, no agent-session variable, and the phrase
        // that names the bytes, typed at that terminal (the closure stands for the tty).
        let owner = Authority {
            interactive: true,
            agent_session: None,
            confirmation: None,
        };
        let confirm = |phrase: &str| Some(phrase.to_string());
        let receipt = apply_with(&inputs, &options, Fault::default(), &owner, &confirm)
            .expect("the owner's reviewed apply succeeds");
        assert!(receipt.applied);
        assert_eq!(fs::read_to_string(&dest).unwrap(), PLACEMENT_NEW);
        let installed = fs::read_to_string(&dest).unwrap();
        let leaked: &'static str = Box::leak(installed.into_boxed_str());
        assert!(Placement::parse(leaked, PolicySource::Private).is_ok(), "the change takes effect");

        // The lane's shape: the same confirmation, but an agent session is set. Refused, and
        // nothing is written.
        let dest2 = dir.path().join("live/placement-policy-2.json");
        let mut input2 = PolicyInput::to(PolicyKind::Placement, source, dest2.clone());
        input2.live = Some(PolicyKind::Placement.paths()[0].clone());
        let lane = Authority {
            interactive: true,
            agent_session: Some("PI_SESSION_ID".to_string()),
            confirmation: None,
        };
        let err = apply_with(&[input2], &options, Fault::default(), &lane, &confirm).unwrap_err();
        assert!(err.contains("agent session"), "{err}");
        assert!(!dest2.exists(), "a lane's apply wrote the policy");
    }

    fn stand_in_tty(line: Option<String>) {
        TEST_TTY_LINE.with(|cell| *cell.borrow_mut() = line);
    }

    fn stand_in_interactive(interactive: Option<bool>) {
        TEST_INTERACTIVE.with(|cell| *cell.borrow_mut() = interactive);
    }

    fn a_live_input(dir: &Path, name: &str) -> (PolicyInput, PathBuf) {
        let dest = dir.join(format!("live/{name}"));
        let source = write(dir, &format!("{name}.src.json"), PLACEMENT_NEW);
        let mut input = PolicyInput::to(PolicyKind::Placement, source, dest.clone());
        input.live = Some(PolicyKind::Placement.paths()[0].clone());
        (input, dest)
    }

    #[test]
    fn s4_the_public_apply_is_the_reviewed_path_the_doc_names() {
        // The reviewed path's own function, through the PUBLIC `apply`: `Authority::from_process`
        // (the process's own agent-session scan and terminal read) and `read_tty_confirmation`
        // (the ask at the terminal) are the code the doc names, not an injected closure. The one
        // thing a test cannot hold is a controlling tty: the typed line stands in, padded, so
        // the real trim and compare still run.
        let dir = tempfile::tempdir().unwrap();
        let options = ApplyOptions {
            allow_narrow: true,
            ..ApplyOptions::default()
        };
        let phrase =
            confirmation_phrase(&[(PolicyKind::Placement, sha256(PLACEMENT_NEW.as_bytes()))]);

        // The owner's shape: no agent-session variable in this process's environment (the scan
        // runs and finds none), and the phrase typed at the terminal.
        for var in AGENT_SESSION_VARS {
            std::env::remove_var(var);
        }
        stand_in_interactive(Some(true));
        let (input, dest) = a_live_input(dir.path(), "placement-policy.json");
        stand_in_tty(Some(format!("  {phrase}  ")));
        let receipt = apply(&[input], &options)
            .expect("the owner's reviewed apply through the public path succeeds");
        assert!(receipt.applied);
        assert_eq!(fs::read_to_string(&dest).unwrap(), PLACEMENT_NEW);

        // Anything else typed at the terminal is a refusal, and nothing is written.
        let (input, dest) = a_live_input(dir.path(), "placement-policy-2.json");
        stand_in_tty(Some("apply".to_string()));
        let err = apply(&[input], &options).unwrap_err();
        assert!(err.contains("the confirmation did not match"), "{err}");
        assert!(!dest.exists(), "a wrong confirmation wrote the policy");

        // An agent-session variable in the process is refused BEFORE the ask: the line at the
        // terminal is never consumed.
        let (input, dest) = a_live_input(dir.path(), "placement-policy-3.json");
        std::env::set_var("PI_SESSION_ID", "s4-public-apply-lane");
        stand_in_tty(Some(phrase.clone()));
        let err = apply(&[input], &options).unwrap_err();
        assert!(err.contains("agent session"), "{err}");
        assert!(!dest.exists(), "an agent-shaped apply wrote the policy");
        std::env::remove_var("PI_SESSION_ID");

        // And with no terminal to ask at (the tool-call shape, the process's own read), the
        // public apply refuses too - again before consuming the line.
        let (input, dest) = a_live_input(dir.path(), "placement-policy-4.json");
        stand_in_interactive(None);
        stand_in_tty(Some(phrase));
        let err = apply(&[input], &options).unwrap_err();
        assert!(err.contains("no interactive terminal"), "{err}");
        assert!(!dest.exists(), "a piped apply wrote the policy");

        stand_in_tty(None);
    }

    #[cfg(unix)]
    #[test]
    fn the_installed_policy_and_receipt_are_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("live")).unwrap();
        let record = dir.path().join("receipt.json");
        let inputs = inputs(dir.path(), PLACEMENT_NEW, REMOTE_NEW);
        apply(
            &inputs,
            &ApplyOptions {
                record: Some(record.clone()),
                ..ApplyOptions::default()
            },
        )
        .unwrap();
        for path in [dir.path().join("live/placement-policy.json"), record] {
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{} is {mode:o}", path.display());
        }
    }
}
