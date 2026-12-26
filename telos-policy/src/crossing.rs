//! Unit / organisation / group crossing decisions. The embedded Cedar is the policy of record;
//! the reader of the record resolves current grants, their expiry and explicit denies.
use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request, RestrictedExpression,
};
use std::str::FromStr;

pub const CROSSING_CEDAR: &str = include_str!("../policies/cedar/crossing.cedar");

#[derive(Clone, Copy, Debug, Default)]
pub struct CrossingFacts {
    pub same_unit: bool,
    pub same_organisation: bool,
    pub published: bool,
    pub role_allowed: bool,
    pub granted: bool,
    pub denied: bool,
}

pub struct CrossingGate {
    policies: PolicySet,
}
impl CrossingGate {
    pub fn embedded() -> Result<Self, String> {
        Self::from_cedar(CROSSING_CEDAR)
    }
    pub fn from_cedar(source: &str) -> Result<Self, String> {
        Ok(Self {
            policies: PolicySet::from_str(source).map_err(|e| e.to_string())?,
        })
    }
    /// A construction/evaluation error and an unknown action are denials.
    pub fn allows(&self, action: &str, f: CrossingFacts) -> bool {
        if !matches!(action, "read" | "write") {
            return false;
        }
        self.evaluate(action, f).unwrap_or(false)
    }
    fn evaluate(&self, action: &str, f: CrossingFacts) -> Result<bool, String> {
        let context = Context::from_pairs([
            (
                "same_unit".to_string(),
                RestrictedExpression::new_bool(f.same_unit),
            ),
            (
                "same_organisation".to_string(),
                RestrictedExpression::new_bool(f.same_organisation),
            ),
            (
                "published".to_string(),
                RestrictedExpression::new_bool(f.published),
            ),
            (
                "role_allowed".to_string(),
                RestrictedExpression::new_bool(f.role_allowed),
            ),
            (
                "granted".to_string(),
                RestrictedExpression::new_bool(f.granted),
            ),
            (
                "denied".to_string(),
                RestrictedExpression::new_bool(f.denied),
            ),
        ])
        .map_err(|e| e.to_string())?;
        let principal = EntityUid::from_str("Principal::\"caller\"").map_err(|e| e.to_string())?;
        let resource = EntityUid::from_str("Surface::\"target\"").map_err(|e| e.to_string())?;
        let action =
            EntityUid::from_str(&format!("Action::\"{action}\"")).map_err(|e| e.to_string())?;
        let request =
            Request::new(principal, action, resource, context, None).map_err(|e| e.to_string())?;
        let result = Authorizer::new().is_authorized(&request, &self.policies, &Entities::empty());
        Ok(result.decision() == Decision::Allow && result.diagnostics().errors().next().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_matrix_and_forbid_precedence() {
        let gate = CrossingGate::embedded().unwrap();
        for same_unit in [false, true] {
            for same_organisation in [false, true] {
                for published in [false, true] {
                    for role_allowed in [false, true] {
                        for granted in [false, true] {
                            for denied in [false, true] {
                                for action in ["read", "write"] {
                                    let f = CrossingFacts {
                                        same_unit,
                                        same_organisation,
                                        published,
                                        role_allowed,
                                        granted,
                                        denied,
                                    };
                                    let allowed = role_allowed
                                        && !denied
                                        && (same_unit
                                            || (same_organisation
                                                && published
                                                && action == "read")
                                            || (!same_organisation && granted))
                                        && !(!same_unit
                                            && same_organisation
                                            && (action != "read" || !published));
                                    assert_eq!(gate.allows(action, f), allowed, "{action}: {f:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(!gate.allows(
            "unknown",
            CrossingFacts {
                same_unit: true,
                role_allowed: true,
                ..Default::default()
            }
        ));
        assert!(CrossingGate::from_cedar("broken policy").is_err());
        let bad = CrossingGate::from_cedar("permit(principal, action, resource); forbid(principal, action, resource) when { context.missing }; ").unwrap();
        assert!(
            !bad.allows("read", CrossingFacts::default()),
            "evaluation errors cannot allow"
        );
    }
}
