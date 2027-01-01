//! Session-local reverse dependencies. Authorization is refreshed from
//! the host on every batch. A checkpoint caches edges only, never authority.
use super::*;

pub(super) type Route = (u64, Vec<usize>, Vec<usize>);
#[derive(Default)]
pub(super) struct Routing {
    roots: BTreeMap<u64, Vec<String>>,
    inputs: BTreeMap<u64, BTreeSet<String>>,
    readers: BTreeMap<String, BTreeSet<u64>>,
    dirty: BTreeSet<u64>,
    edges: usize,
    pub(super) revision: u64,
}
impl Routing {
    pub(super) fn snapshot(&self, ids: &[&String]) -> Result<Vec<Route>, AgentError> {
        // Dirty edges must be resolved on recovery, never persisted as clean.
        let ordinal = |id: &String| ids.binary_search(&id).map_err(|_| invalid());
        self.roots
            .iter()
            .filter(|(seq, _)| !self.dirty.contains(seq))
            .map(|(&seq, roots)| {
                let inputs = self.inputs.get(&seq).ok_or_else(invalid)?;
                let extra = inputs
                    .iter()
                    .filter(|id| !roots.contains(id))
                    .map(ordinal)
                    .collect::<Result<_, _>>()?;
                Ok((
                    seq,
                    roots.iter().map(ordinal).collect::<Result<_, _>>()?,
                    extra,
                ))
            })
            .collect()
    }
    pub(super) fn restore(ids: &[String], routes: Vec<Route>) -> Result<Self, AgentError> {
        let mut result = Self::default();
        if routes.len() > 4096 {
            return Err(invalid());
        }
        let get = |i: usize| ids.get(i).cloned().ok_or_else(invalid);
        for (seq, roots, extra) in routes {
            if roots.len() > 4096 || result.roots.contains_key(&seq) {
                return Err(invalid());
            }
            let roots = roots.into_iter().map(get).collect::<Result<Vec<_>, _>>()?;
            let mut inputs = extra
                .into_iter()
                .map(get)
                .collect::<Result<BTreeSet<_>, _>>()?;
            inputs.extend(roots.iter().cloned());
            result.bind(seq, &roots, inputs)?;
        }
        Ok(result)
    }
    pub(super) fn invalidate(&mut self, id: &str) {
        if let Some(readers) = self.readers.get(id) {
            self.dirty.extend(readers);
        }
    }
    fn forget(&mut self, seq: u64) {
        self.roots.remove(&seq);
        self.dirty.remove(&seq);
        if let Some(ids) = self.inputs.remove(&seq) {
            self.edges -= ids.len();
            for id in ids {
                if let Some(seqs) = self.readers.get_mut(&id) {
                    seqs.remove(&seq);
                    if seqs.is_empty() {
                        self.readers.remove(&id);
                    }
                }
            }
        }
    }
    fn bind(
        &mut self,
        seq: u64,
        roots: &[String],
        inputs: BTreeSet<String>,
    ) -> Result<(), AgentError> {
        self.forget(seq);
        if self.edges + inputs.len() > 262144 {
            return Err(invalid());
        }
        self.edges += inputs.len();
        for id in &inputs {
            self.readers.entry(id.clone()).or_default().insert(seq);
        }
        self.inputs.insert(seq, inputs);
        self.roots.insert(seq, roots.to_vec());
        Ok(())
    }
}
impl MemoryDependencies {
    /// Like dispatch_suffix, returning only claims for newly subscribed or
    /// affected recalls. The host supplies the complete current authorized
    /// sequence set for this session, including after restore. Continue to
    /// drain the durable inbox independently. On error discard this index
    /// and replay from the last successful checkpoint, as for dispatch_suffix.
    pub fn dispatch_affected(
        &mut self,
        log: &mut EventLog,
        expected_cursor: u64,
        rows: &[MemoryRecord],
        authorized: &BTreeSet<u64>,
    ) -> Result<BTreeMap<u64, (MemoryChanges, ClaimOutcome)>, AgentError> {
        if self.cursor() != expected_cursor || authorized.len() > 4096 {
            return Err(invalid());
        }
        let retired: Vec<_> = self
            .subscriptions
            .roots
            .keys()
            .filter(|s| !authorized.contains(s))
            .copied()
            .collect();
        for seq in retired {
            self.subscriptions.forget(seq);
        }
        // Compare roots even when sequence numbers are reused by a new log.
        for &seq in authorized {
            let event = log
                .events()
                .get(usize::try_from(seq).map_err(|_| invalid())?)
                .ok_or_else(invalid)?;
            let EventKind::MemoryUse(recall) = &event.kind else {
                return Err(invalid());
            };
            if event.seq != seq || recall.session != self.session || recall.memory_ids.len() > 4096
            {
                return Err(invalid());
            }
            if self.subscriptions.roots.get(&seq) != Some(&recall.memory_ids) {
                self.subscriptions.dirty.insert(seq);
            }
        }
        for row in rows {
            self.append(row)?;
        }
        let mut claims = BTreeMap::new();
        while let Some(seq) = self.subscriptions.dirty.pop_first() {
            if !authorized.contains(&seq) {
                continue;
            }
            let EventKind::MemoryUse(recall) = &log.events()[seq as usize].kind else {
                return Err(invalid());
            };
            let mut inputs = BTreeSet::new();
            let delta = self.resolve(&recall.memory_ids, |id| {
                inputs.insert(id.to_owned());
            })?;
            self.subscriptions.bind(seq, &recall.memory_ids, inputs)?;
            if !delta.is_empty() {
                if let Some(claim) =
                    log.claim_indexed_memory_update(&self.workspace, &self.session, seq, self)?
                {
                    claims.insert(seq, claim);
                }
            }
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_facts_and_revocation() {
        let mut routing = Routing::default();
        for i in 0..10 {
            routing
                .bind(i, &[], ["shared".into(), format!("own{i}")].into())
                .unwrap();
        }
        routing.invalidate("own2");
        assert_eq!(routing.dirty, [2].into());
        routing.forget(2);
        routing.invalidate("shared");
        assert_eq!(routing.dirty.len(), 9);
        assert!(!routing.dirty.contains(&2));
        routing.bind(3, &[], ["replacement".into()].into()).unwrap();
        assert!(!routing.readers["shared"].contains(&3));
        routing.invalidate("replacement");
        assert!(routing.dirty.contains(&3));
    }
}
