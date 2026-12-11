//! The agent-as-employee principal: a subject-level Cedar model for staff RBAC.
//!
//! The two older entry points (`PolicyEngine::authorize` for margin's money
//! proposals and `PolicyEngine::authorize_tool_call` for a coding agent's tool
//! call) derive their Cedar principal from `tenant_id` alone
//! (`Margin::Agent::"agent-{tenant_id}"`): no subject, no attributes beyond the
//! tenant, no parents, no schema. This module is the third, subject-level shape
//! (item 449 step 2): a principal that carries who the caller is, which groups
//! it belongs to, and which features it holds, plus the resource and action it
//! is asking about.
//!
//! The shapes are the reviewed design's (`work/sweep/r62/item-449/step-2-identity.md`
//! §2.2-2.3). Two refinements were forced by the schema (the design says its
//! syntax is unverified until this lane's parse test runs):
//!
//! * `Principal` carries `principal_id` (its own entity id as a string) so a
//!   policy can compare it with `Resource.owner_principal`, which the receipt
//!   records as a string. Cedar has no `principal.id` accessor and a String
//!   attribute cannot be compared with an entity reference.
//! * `staff_member_id` is the empty string when the principal has no staff row,
//!   because the schema's attribute is a `String`; the policy's hard forbid is
//!   what turns that into "not an employee".
//!
//! Groups project as roles here (decision D2-6): a Cedar policy can only read
//! attributes of `principal`, `resource`, `context` and `action`, so a group's
//! roles and a role's features are flattened onto the principal at construction
//! time by [`StaffPrincipal::project_group_roles`]. The group entities are still
//! materialised as the principal's parents, so a policy that wants raw group
//! membership can write `principal in Staff::Group::"..."`.

use std::collections::BTreeSet;

/// What kind of subject sits behind a principal. An agent is an employee, not
/// a service account: it is the same kind of subject as a human, with a staff
/// row, a directory entry and a scoped role (see the design's §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StaffPrincipalKind {
    Human,
    Agent,
}

impl StaffPrincipalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }

    pub fn is_agent(self) -> bool {
        matches!(self, Self::Agent)
    }
}

impl std::fmt::Display for StaffPrincipalKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A group the principal belongs to. Groups are the piece Open Mercato does
/// not have (its RBAC is role ACLs plus a per-user override), so they live in
/// telos-policy and are projected into Open Mercato as roles when a group needs
/// an in-product surface (decision D2-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffGroup {
    pub slug: String,
    pub name: String,
    pub roles: BTreeSet<String>,
}

impl StaffGroup {
    pub fn new(slug: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            name: name.into(),
            roles: BTreeSet::new(),
        }
    }

    #[must_use]
    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.roles.insert(role.into());
        self
    }
}

/// A scoped role: the feature list (Open Mercato's `RoleAcl`) and the
/// organizations it is pinned to. Groups name roles; roles grant features.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffRole {
    pub name: String,
    pub features: BTreeSet<String>,
    pub organizations: BTreeSet<String>,
}

impl StaffRole {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            features: BTreeSet::new(),
            organizations: BTreeSet::new(),
        }
    }

    #[must_use]
    pub fn with_feature(mut self, feature: impl Into<String>) -> Self {
        self.features.insert(feature.into());
        self
    }

    #[must_use]
    pub fn in_organization(mut self, organization: impl Into<String>) -> Self {
        self.organizations.insert(organization.into());
        self
    }
}

/// The subject a decision is made about: `Staff::Principal::"<tenant>:<kind>:<user_id>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffPrincipal {
    pub tenant_id: String,
    pub org_id: String,
    pub kind: StaffPrincipalKind,
    pub user_id: String,
    /// The external identity: peregrine's `VerifiedCaller::principal()` or
    /// Open Mercato's `auth.sub`.
    pub subject: String,
    /// The API key id, empty for a session.
    pub key_id: String,
    /// The staff row this principal is linked to. `None` is "not in the staff
    /// directory", which the policy treats as "not an employee".
    pub staff_member_id: Option<String>,
    /// The effective feature list (own grants plus every feature projected
    /// from the principal's groups' roles).
    pub features: BTreeSet<String>,
    pub groups: Vec<StaffGroup>,
    /// Role names projected from group membership by
    /// [`Self::project_group_roles`].
    pub roles: BTreeSet<String>,
}

impl StaffPrincipal {
    fn new(
        kind: StaffPrincipalKind,
        tenant_id: impl Into<String>,
        org_id: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            org_id: org_id.into(),
            kind,
            user_id: user_id.into(),
            subject: String::new(),
            key_id: String::new(),
            staff_member_id: None,
            features: BTreeSet::new(),
            groups: Vec::new(),
            roles: BTreeSet::new(),
        }
    }

    pub fn human(
        tenant_id: impl Into<String>,
        org_id: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Self {
        Self::new(StaffPrincipalKind::Human, tenant_id, org_id, user_id)
    }

    /// An agent principal. It becomes an *employee* only once
    /// [`Self::with_staff_member`] links it to a staff row.
    pub fn agent(
        tenant_id: impl Into<String>,
        org_id: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Self {
        Self::new(StaffPrincipalKind::Agent, tenant_id, org_id, user_id)
    }

    #[must_use]
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    #[must_use]
    pub fn with_key_id(mut self, key_id: impl Into<String>) -> Self {
        self.key_id = key_id.into();
        self
    }

    #[must_use]
    pub fn with_feature(mut self, feature: impl Into<String>) -> Self {
        self.features.insert(feature.into());
        self
    }

    /// Link the principal to its staff row. For an agent this is the
    /// "agents are employees" link: the same `staff_team_members.user_id` a
    /// person has.
    #[must_use]
    pub fn with_staff_member(mut self, staff_member_id: impl Into<String>) -> Self {
        self.staff_member_id = Some(staff_member_id.into());
        self
    }

    #[must_use]
    pub fn in_group(mut self, group: StaffGroup) -> Self {
        self.groups.push(group);
        self
    }

    pub fn is_agent(&self) -> bool {
        self.kind.is_agent()
    }

    /// Whether the principal is in the staff directory at all.
    pub fn has_staff_link(&self) -> bool {
        self.staff_member_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
    }

    /// Whether the principal carries an external identity. A whitespace-only
    /// subject is no subject: the staff entry point refuses to decide on a
    /// principal without one, because four-eyes approval compares subjects and
    /// an empty subject would make that comparison meaningless.
    pub fn has_subject(&self) -> bool {
        !self.subject.trim().is_empty()
    }

    /// The stable principal id: `<tenant>:<kind>:<user_id>`, the Cedar entity id.
    pub fn uid(&self) -> String {
        format!("{}:{}:{}", self.tenant_id, self.kind.as_str(), self.user_id)
    }

    /// Project groups as roles (decision D2-6): every role named by a group the
    /// principal is in contributes its name to [`Self::roles`] and each of its
    /// features to [`Self::features`]. A role name the catalog does not know is
    /// still recorded as a projected role, and grants nothing.
    ///
    /// A role pinned to organizations (Open Mercato's `RoleAcl.organizationsJson`)
    /// is enforced here: it is projected only when one of its organizations is
    /// the principal's own, so a role scoped to another organization grants this
    /// principal nothing at all. An unpinned role (an empty `organizations`)
    /// projects everywhere.
    ///
    /// This is the flattening a Cedar policy needs: the policy language can
    /// only read attributes of the request's principal, resource, context and
    /// action, so `Group.roles -> Role.features` has to be walked before the
    /// request is built.
    pub fn project_group_roles(&mut self, catalog: &[StaffRole]) {
        let mut projected: BTreeSet<String> = BTreeSet::new();
        for group in &self.groups {
            for role_name in &group.roles {
                match catalog.iter().find(|r| &r.name == role_name) {
                    Some(role) => {
                        if !role.organizations.is_empty()
                            && !role.organizations.contains(&self.org_id)
                        {
                            continue;
                        }
                        projected.insert(role_name.clone());
                        self.features.extend(role.features.iter().cloned());
                    }
                    None => {
                        projected.insert(role_name.clone());
                    }
                }
            }
        }
        self.roles.extend(projected);
    }

    /// Builder form of [`Self::project_group_roles`].
    #[must_use]
    pub fn with_group_roles(mut self, catalog: &[StaffRole]) -> Self {
        self.project_group_roles(catalog);
        self
    }
}

/// What the principal is trying to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StaffActionKind {
    Read,
    Write,
    Approve,
    Propose,
}

impl StaffActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Approve => "approve",
            Self::Propose => "propose",
        }
    }

    /// Actions that mutate a staff record, and therefore need the principal to
    /// be a real employee (a staff link) and a feature.
    pub fn is_employee_action(self) -> bool {
        !matches!(self, Self::Read)
    }
}

impl std::fmt::Display for StaffActionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The row the action touches: `Staff::Resource::"<tenant>:<type>:<id>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffResource {
    /// `time_entry`, `staff_member`, `time_report`, `document`,
    /// `form_submission`, `journal_entry`, `ledger_account`.
    pub resource_type: String,
    pub id: String,
    pub org_id: String,
    /// The principal id that owns the row, as a string (see the module doc).
    pub owner_principal: String,
    /// The time-entry source id (`nexus-work-record` for agent-written rows).
    pub source: String,
    /// `locked_report_id IS NOT NULL` in Open Mercato.
    pub locked: bool,
    pub staff_member_id: String,
}

impl StaffResource {
    pub fn new(
        resource_type: impl Into<String>,
        id: impl Into<String>,
        org_id: impl Into<String>,
    ) -> Self {
        Self {
            resource_type: resource_type.into(),
            id: id.into(),
            org_id: org_id.into(),
            owner_principal: String::new(),
            source: String::new(),
            locked: false,
            staff_member_id: String::new(),
        }
    }

    pub fn time_entry(
        id: impl Into<String>,
        org_id: impl Into<String>,
        owner: &StaffPrincipal,
        source: impl Into<String>,
    ) -> Self {
        Self {
            resource_type: "time_entry".into(),
            id: id.into(),
            org_id: org_id.into(),
            owner_principal: owner.uid(),
            source: source.into(),
            locked: false,
            staff_member_id: owner.staff_member_id.clone().unwrap_or_default(),
        }
    }

    #[must_use]
    pub fn owned_by(mut self, owner: &StaffPrincipal) -> Self {
        self.owner_principal = owner.uid();
        self
    }

    #[must_use]
    pub fn from_source(mut self, source: impl Into<String>) -> Self {
        self.source = source.into();
        self
    }

    #[must_use]
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn uid(&self, tenant_id: &str) -> String {
        format!("{}:{}:{}", tenant_id, self.resource_type, self.id)
    }
}

/// An attempted action plus the request context it carries. The resource is
/// part of the action because every clause is scoped by it; the tenant and
/// organization are repeated in the context because a cross-tenant request is
/// exactly what the first hard forbid checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffAction {
    pub kind: StaffActionKind,
    pub resource: StaffResource,
    pub tenant_id: String,
    pub org_id: String,
    /// The feature the action needs, e.g. `staff.timesheets.manage_own`.
    pub required_feature: String,
    /// The kind of principal that proposed the row, for four-eyes approval.
    pub proposed_by_kind: String,
    /// The proposing principal's `subject`.
    pub proposed_by_principal: String,
    /// The write's source, mirrored into the context.
    pub source: String,
}

impl StaffAction {
    pub fn new(
        kind: StaffActionKind,
        tenant_id: impl Into<String>,
        org_id: impl Into<String>,
        resource: StaffResource,
    ) -> Self {
        Self {
            kind,
            source: resource.source.clone(),
            resource,
            tenant_id: tenant_id.into(),
            org_id: org_id.into(),
            required_feature: String::new(),
            proposed_by_kind: String::new(),
            proposed_by_principal: String::new(),
        }
    }

    pub fn read(tenant_id: impl Into<String>, resource: StaffResource) -> Self {
        let org = resource.org_id.clone();
        Self::new(StaffActionKind::Read, tenant_id, org, resource)
    }

    pub fn write(tenant_id: impl Into<String>, resource: StaffResource) -> Self {
        let org = resource.org_id.clone();
        Self::new(StaffActionKind::Write, tenant_id, org, resource)
    }

    pub fn approve(tenant_id: impl Into<String>, resource: StaffResource) -> Self {
        let org = resource.org_id.clone();
        Self::new(StaffActionKind::Approve, tenant_id, org, resource)
    }

    pub fn propose(tenant_id: impl Into<String>, resource: StaffResource) -> Self {
        let org = resource.org_id.clone();
        Self::new(StaffActionKind::Propose, tenant_id, org, resource)
    }

    #[must_use]
    pub fn with_required_feature(mut self, feature: impl Into<String>) -> Self {
        self.required_feature = feature.into();
        self
    }

    #[must_use]
    pub fn proposed_by(mut self, kind: StaffPrincipalKind, subject: impl Into<String>) -> Self {
        self.proposed_by_kind = kind.as_str().into();
        self.proposed_by_principal = subject.into();
        self
    }

    #[must_use]
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = source.into();
        self
    }
}
