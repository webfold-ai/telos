//! Record a qualified pull request and make its independent review claimable in one frame.
use super::{
    add_tasks, err, Actor, Completion, Dependency, DependencyKind, RecoveryPolicy, Result, Task,
    TaskSpec, Tasks,
};

pub(super) fn submit(
    tasks: &mut Tasks,
    actor: &Actor,
    repository: &str,
    pull: u64,
    head: &str,
    recovery: RecoveryPolicy,
    now: u64,
) -> Result<(Vec<String>, Vec<Task>)> {
    let segment = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if !repository
        .split_once('/')
        .is_some_and(|(owner, name)| segment(owner) && segment(name))
        || pull == 0
        || !matches!(head.len(), 40 | 64)
        || !head.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(err(
            "review requires an owner/repository, pull number and full commit ID",
        ));
    }
    recovery.validate()?;
    if recovery.claim_ttl_ms.is_none() && recovery.heartbeat_interval_ms.is_none() {
        return Err(err("review requires a claim TTL or a heartbeat lease"));
    }
    let reference = format!(
        "{}#{pull}@{}",
        repository.to_ascii_lowercase(),
        head.to_ascii_lowercase()
    );
    let source_id = format!("qualified:{reference}");
    let review_id = format!("review:{reference}");
    let source = TaskSpec {
        id: source_id.clone(),
        title: format!("Qualified {reference}"),
        requires_review: true,
        ..TaskSpec::default()
    };
    let review = TaskSpec {
        id: review_id.clone(),
        title: format!("Review {reference}"),
        kind: Some("review".into()),
        recovery,
        dependencies: vec![Dependency {
            id: source_id.clone(),
            kind: DependencyKind::IndependentReview,
        }],
        ..TaskSpec::default()
    };
    if let Some(stored) = tasks.get(&source_id) {
        if stored.spec != source
            || !stored.completed
            || !stored
                .owner
                .as_ref()
                .is_some_and(|owner| owner.agent == actor.agent)
            || !tasks.get(&review_id).is_some_and(|row| row.spec == review)
        {
            return Err(err(
                "qualified revision conflicts with a recorded submission",
            ));
        }
        return Ok((vec![source_id, review_id], vec![]));
    }
    if tasks.get(&review_id).is_some() {
        return Err(err("review task ID already exists"));
    }
    let (ids, mut changes) = add_tasks(tasks, None, vec![source, review], actor)?;
    let qualified = &mut changes[0];
    qualified.owner = Some(actor.clone());
    qualified.completed = true;
    qualified.work.generation = 1;
    qualified.work.claimed_ms = Some(now);
    qualified.work.completion = Some(Completion {
        result: Some(reference),
        files: vec![],
    });
    Ok((ids, changes))
}
