//! Step 5 of the completion loop: "the system breaks the spec into tasks."
//! (agent-completion-governance-intent.md §4, §3's "Plan" definition: "an
//! ordered list of tasks that satisfies a spec.") `Plan` itself only holds
//! the ordering (`task_ids`); the `Task` records it orders are built and
//! persisted independently (`crate::task`), same relationship `WorkOrder`
//! has to its `steps` in telos-workorder, generalized to cross-session,
//! durable tasks instead of in-memory `WorkStep`s.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub id: Uuid,
    pub spec_id: Uuid,
    pub task_ids: Vec<Uuid>,
}

impl Plan {
    pub fn new(spec_id: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            spec_id,
            task_ids: Vec::new(),
        }
    }

    pub fn add_task(mut self, task_id: Uuid) -> Self {
        self.task_ids.push(task_id);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_task_preserves_order() {
        let spec_id = Uuid::new_v4();
        let (t1, t2) = (Uuid::new_v4(), Uuid::new_v4());
        let plan = Plan::new(spec_id).add_task(t1).add_task(t2);
        assert_eq!(plan.task_ids, vec![t1, t2]);
    }
}
