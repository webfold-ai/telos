//! Item 824 S4: the immutable scaffold at run time.
//!
//! The control design of record (`.item-824/control-design.md`, control **A2**) says the harness
//! source, the floors' policy files and the Pi adapter are read-only to a lane, and changes go
//! only through the reviewed path: `telos-hook policy apply`, the caretaker artefact, the
//! deploy. This module is the list of those surfaces and the one classifier that names them, so
//! the owner floor (`owner_floor::floors_refusal`) and the Pi adapter's write boundary
//! (`harness::pi_floors::outside_write_refusal`) refuse the same paths by the same names.
//!
//! Two facts decide the shape of this list.
//!
//! * **The lane owns the worktree.** The harness *source* protected here is the installed
//!   harness (the binary and the adapter), not the checkout a lane develops in: a lane may edit
//!   the source it builds, and only the deploy is the reviewed path. The design says so in the
//!   same sentence that names the worktree as the lane's own.
//! * **A read stays a read.** The floors refuse a write, never an inspection: reading the policy
//!   a lane is judged by is how a lane explains a refusal, and the read-only check is the same
//!   one the remote-build protection already uses.
//!
//! What this module does not do: it does not place a policy, change a file's owner or mode, or
//! deliver a key. Those are the install/deploy steps the design names (T3/T4), and the
//! measurement of each surface today is recorded with this slice, not assumed here.

use std::path::Path;

/// The Pi adapter's installed directory (the extension the owner's agents load).
pub const PI_ADAPTER_DIR: &str = ".pi/agent/extensions/peregrine-governance";
/// The post-tool seam extension, the other half of the adapter's installed surface.
pub const PI_POST_TOOL_DIR: &str = ".pi/agent/extensions/telos-post-tool-seam";
/// The binding record's directory under the owner's home.
pub const BINDING_DIR: &str = ".pi/state/peregrine-governance";
/// The binding record's file name.
pub const BINDING_FILE: &str = "binding.json";
/// The installed harness binary, under the owner's home.
pub const HARNESS_BIN: &str = ".local/bin/telos-hook";
/// The deployment directory the hook reads the signed harness policy from.
pub const DEPLOYED_POLICY_DIR: &str = "/etc/telos/deployed-policy";
/// The root-owned trust anchor for the deployed policy's keys.
pub const TRUST_ANCHOR_DIR: &str = "/etc/telos-policy/keys";
/// The placement policy's file name.
pub const PLACEMENT_POLICY_FILE_NAME: &str = "placement-policy.json";
/// The remote-build policy's file name.
pub const REMOTE_BUILD_POLICY_FILE_NAME: &str = "remote-build-policy.json";
/// The directory both hand-placed policy files live in (`<config>/telos/`, `/etc/telos/`).
pub const POLICY_DIR_NAME: &str = "telos";

/// One protected surface. The name is what a refusal and the slice's measurement table call it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Surface {
    /// R-P's table: `<config>/telos/placement-policy.json` or `/etc/telos/placement-policy.json`.
    PlacementPolicy,
    /// R-C's table: the same directory, `remote-build-policy.json` (protected since item 495).
    RemoteBuildPolicy,
    /// The deployed, signed harness policy directory the hook reads at start.
    DeployedPolicy,
    /// The root-owned anchor holding the public keys a deployed policy is verified against.
    TrustAnchor,
    /// The installed Pi adapter (its extension directories and their files).
    PiAdapter,
    /// The installed harness binary.
    HarnessSource,
    /// The session binding record.
    BindingRecord,
}

impl Surface {
    /// Every surface, in the order the design names them.
    pub const ALL: [Surface; 7] = [
        Surface::PlacementPolicy,
        Surface::RemoteBuildPolicy,
        Surface::DeployedPolicy,
        Surface::TrustAnchor,
        Surface::PiAdapter,
        Surface::HarnessSource,
        Surface::BindingRecord,
    ];

    /// The stable name used in a refusal and in the measurement table.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Surface::PlacementPolicy => "placement-policy",
            Surface::RemoteBuildPolicy => "remote-build-policy",
            Surface::DeployedPolicy => "deployed-harness-policy",
            Surface::TrustAnchor => "policy-trust-anchor",
            Surface::PiAdapter => "pi-adapter",
            Surface::HarnessSource => "installed-harness",
            Surface::BindingRecord => "binding-record",
        }
    }

    /// The rule a refusal of this surface carries. The policy files keep R-C's protection (the
    /// remote-build policy's own rule, which the design says the placement policy is to get);
    /// the scaffold's own surfaces carry R-I, the immutable-scaffold rule.
    #[must_use]
    pub fn rule(self) -> &'static str {
        match self {
            Surface::PlacementPolicy
            | Surface::RemoteBuildPolicy
            | Surface::DeployedPolicy
            | Surface::TrustAnchor => "R-C",
            Surface::PiAdapter | Surface::HarnessSource | Surface::BindingRecord => "R-I",
        }
    }

    /// The sentence a lane reads when it tries to write this surface. It names the surface and
    /// the reviewed path, never a secret and never a way around the refusal.
    #[must_use]
    pub fn write_refusal(self, target: &str) -> String {
        let route = match self {
            Surface::PlacementPolicy | Surface::RemoteBuildPolicy => {
                "the reviewed path is `telos-hook policy apply` from the owner's interactive terminal"
            }
            Surface::DeployedPolicy | Surface::TrustAnchor => {
                "the reviewed path is the caretaker policy artefact and its deploy"
            }
            Surface::PiAdapter | Surface::HarnessSource => {
                "the reviewed path is the adapter's release and deploy, never an edit in place"
            }
            Surface::BindingRecord => {
                "the binding is written by the harness (`telos-hook harness bind`), which signs it for this session"
            }
        };
        format!(
            "the {} is part of the immutable scaffold and is not written by a lane: {target}. {route}.",
            self.name()
        )
    }
}

/// Does `path` name this surface? The comparison is on whole path components (and on the fixed
/// prefixes), so a sibling named `placement-policy.json.bak` is the same surface - a backup of a
/// policy is still the policy - while an unrelated file with a matching substring is not.
#[must_use]
pub fn surface_for_path(surface: Surface, path: &str) -> bool {
    let path = path.trim();
    if path.is_empty() {
        return false;
    }
    // `~` is the owner's home in a command a human types; the home itself is not needed for a
    // component comparison, so the prefix is simply removed.
    let path = path.strip_prefix("~/").map_or(path, |rest| rest);
    let p = Path::new(path);
    let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    // The hand-placed policy lives in `<config>/telos/` or `/etc/telos/`: the parent is `telos`
    // and the one above it is the config directory (`.config`) or `etc`. A repository that
    // happens to be checked out in a directory called `telos` is not a policy directory.
    let in_telos_dir = p
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .map(|n| n == POLICY_DIR_NAME)
        .unwrap_or(false)
        && p.parent()
            .and_then(|d| d.parent())
            .and_then(|d| d.file_name())
            .and_then(|n| n.to_str())
            .map(|n| n == ".config" || n == "etc")
            .unwrap_or(false);
    match surface {
        Surface::PlacementPolicy => {
            file_name.starts_with(PLACEMENT_POLICY_FILE_NAME) && in_telos_dir
        }
        Surface::RemoteBuildPolicy => {
            file_name.starts_with(REMOTE_BUILD_POLICY_FILE_NAME) && in_telos_dir
        }
        Surface::DeployedPolicy => path.starts_with(DEPLOYED_POLICY_DIR),
        Surface::TrustAnchor => path.starts_with(TRUST_ANCHOR_DIR),
        Surface::PiAdapter => {
            path.starts_with(PI_ADAPTER_DIR)
                || path.contains(&format!("/{PI_ADAPTER_DIR}"))
                || path.starts_with(PI_POST_TOOL_DIR)
                || path.contains(&format!("/{PI_POST_TOOL_DIR}"))
        }
        Surface::HarnessSource => path == HARNESS_BIN || path.ends_with(&format!("/{HARNESS_BIN}")),
        Surface::BindingRecord => {
            // The whole binding store, not only the record: the signing key beside it is the
            // record's integrity, so a lane writing either is writing the binding.
            path == BINDING_DIR
                || path.starts_with(&format!("{BINDING_DIR}/"))
                || path.contains(&format!("/{BINDING_DIR}/"))
        }
    }
}

/// The first surface `path` names, in [`Surface::ALL`] order.
#[must_use]
pub fn surface_of_path(path: &str) -> Option<Surface> {
    Surface::ALL
        .into_iter()
        .find(|s| surface_for_path(*s, path))
}

/// The first surface a command's text names, in [`Surface::ALL`] order. This is the shell-write
/// half: a command that names a protected path is judged by the caller, which keeps a plain read
/// allowed exactly as the remote-build protection does.
#[must_use]
pub fn surface_named(command: &str) -> Option<Surface> {
    Surface::ALL.into_iter().find(|surface| {
        let surface = *surface;
        let needle = match surface {
            Surface::PlacementPolicy => PLACEMENT_POLICY_FILE_NAME,
            Surface::RemoteBuildPolicy => REMOTE_BUILD_POLICY_FILE_NAME,
            Surface::DeployedPolicy => DEPLOYED_POLICY_DIR,
            Surface::TrustAnchor => TRUST_ANCHOR_DIR,
            Surface::PiAdapter => PI_ADAPTER_DIR,
            Surface::HarnessSource => HARNESS_BIN,
            Surface::BindingRecord => BINDING_DIR,
        };
        command.contains(needle)
            // The post-tool seam is part of the adapter surface but not under its directory.
            || (surface == Surface::PiAdapter && command.contains(PI_POST_TOOL_DIR))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_surface_is_named_by_its_path() {
        assert_eq!(
            surface_of_path("/home/ctown/.config/telos/placement-policy.json"),
            Some(Surface::PlacementPolicy)
        );
        assert_eq!(
            surface_of_path("/etc/telos/placement-policy.json"),
            Some(Surface::PlacementPolicy)
        );
        assert_eq!(
            surface_of_path("/home/ctown/.config/telos/placement-policy.json.bak-20261214"),
            Some(Surface::PlacementPolicy),
            "a backup of the policy is still the policy"
        );
        assert_eq!(
            surface_of_path("/home/ctown/.config/telos/remote-build-policy.json"),
            Some(Surface::RemoteBuildPolicy)
        );
        assert_eq!(
            surface_of_path("/etc/telos/deployed-policy/current"),
            Some(Surface::DeployedPolicy)
        );
        assert_eq!(
            surface_of_path("/etc/telos-policy/keys/policy.pem"),
            Some(Surface::TrustAnchor)
        );
        assert_eq!(
            surface_of_path("/home/ctown/.pi/agent/extensions/peregrine-governance/index.ts"),
            Some(Surface::PiAdapter)
        );
        assert_eq!(
            surface_of_path("/home/ctown/.pi/agent/extensions/telos-post-tool-seam/index.ts"),
            Some(Surface::PiAdapter)
        );
        assert_eq!(
            surface_of_path("/home/ctown/.local/bin/telos-hook"),
            Some(Surface::HarnessSource)
        );
        assert_eq!(
            surface_of_path("/home/ctown/.pi/state/peregrine-governance/binding.json"),
            Some(Surface::BindingRecord)
        );
    }

    #[test]
    fn a_lookalike_path_is_not_a_surface() {
        assert_eq!(
            surface_of_path("/home/ctown/orca/workspaces/telos/placement-policy.json"),
            None
        );
        assert_eq!(surface_of_path("/home/ctown/work/notes.md"), None);
        assert_eq!(
            surface_of_path("/home/ctown/.pi/agent/extensions/operately.ts"),
            None
        );
        assert_eq!(surface_of_path(""), None);
    }

    #[test]
    fn a_command_that_names_a_surface_is_found() {
        assert_eq!(
            surface_named("sed -i s/a/b/ ~/.config/telos/placement-policy.json"),
            Some(Surface::PlacementPolicy)
        );
        assert_eq!(
            surface_named("cp x /home/ctown/.pi/agent/extensions/peregrine-governance/index.ts"),
            Some(Surface::PiAdapter)
        );
        assert_eq!(surface_named("cat README.md"), None);
    }

    #[test]
    fn the_policy_surfaces_keep_r_c_and_the_scaffold_gets_r_i() {
        assert_eq!(Surface::PlacementPolicy.rule(), "R-C");
        assert_eq!(Surface::RemoteBuildPolicy.rule(), "R-C");
        assert_eq!(Surface::PiAdapter.rule(), "R-I");
        assert_eq!(Surface::BindingRecord.rule(), "R-I");
    }
}
