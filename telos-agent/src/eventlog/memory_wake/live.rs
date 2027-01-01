//! Consume pointers from the operator's private iotaDB listener.
//! Store (revision, projection root, prefix) together after durable claims.
//! On failure discard the projection and replay the last committed cursor.
use super::*;
use telos_core::memory::MemoryIndex;

#[derive(serde::Deserialize)]
struct Delivery {
    rev: u64,
    stream: String,
    id: String,
    data: String,
}
// Private, operator-managed iotaDB listener. Only the last processed event
// can advance a cursor. A table head may include other streams or pages.
async fn receive(
    address: std::net::SocketAddr,
    stream: &str,
    since: u64,
) -> Result<Option<Delivery>, String> {
    if !address.ip().is_loopback()
        || stream.is_empty()
        || stream.len() > 200
        || !stream
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("invalid local subscription".into());
    }
    let url = format!(
        "http://{address}/agent-updates/events?stream={stream}&since={since}&limit=1&wait_ms=1000"
    );
    let client = iotadb::http_stack::Client::builder()
        .max_redirects(0)
        .max_response_bytes(1048576)
        .build();
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|_| "iotaDB unavailable")?;
    if response.status().as_u16() != 200 {
        return Err("iotaDB read failed".into());
    }
    let body = response
        .text()
        .await
        .map_err(|_| "iotaDB invalid response")?;
    if body.is_empty() {
        return Ok(None);
    }
    if body.len() > 1048576 {
        return Err("oversized event".into());
    }
    let event: Delivery = serde_json::from_str(&body).map_err(|_| "malformed event")?;
    if event.rev <= since || event.stream != stream || event.id.is_empty() {
        return Err("foreign or stale event".into());
    }
    Ok(Some(event))
}

impl MemoryDependencies {
    /// Resume from the last event paired with the restored DRISL state.
    pub fn delivery_revision(&self) -> u64 {
        self.subscriptions.revision
    }
    /// Publish a zero-based row offset as data and the memory ID as event ID.
    /// The host resolves the committed row under the session's current ACL.
    pub fn memory_stream(&self) -> String {
        format!(
            "memory_{}",
            sha256_hex(
                canonical_json(&serde_json::json!([self.workspace, self.session])).as_bytes()
            )
        )
    }
    /// One long poll. Reauthorize on delivery. No memory body crosses the feed.
    pub async fn poll_iotadb(
        &mut self,
        address: std::net::SocketAddr,
        since: u64,
        log: &mut EventLog,
        index: &MemoryIndex,
        resolve: impl FnOnce(&str, &str, u64, &str) -> Result<MemoryRecord, AgentError>,
        authorize: impl FnOnce(&str, &str, &EventLog) -> Result<BTreeSet<u64>, AgentError>,
    ) -> Result<Option<(u64, BTreeMap<u64, (MemoryChanges, ClaimOutcome)>)>, AgentError> {
        if self.delivery_revision() != since {
            return Err(invalid());
        }
        let Some(event) = receive(address, &self.memory_stream(), since)
            .await
            .map_err(AgentError::Log)?
        else {
            return Ok(None);
        };
        let start = event.data.parse::<u64>().map_err(|_| invalid())?;
        if start != self.cursor() {
            return Err(invalid());
        }
        let authorized = authorize(&self.workspace, &self.session, log)?;
        let row = resolve(&self.workspace, &self.session, start, &event.id)?;
        if row.memory_id != event.id {
            return Err(invalid());
        }
        let rows = std::slice::from_ref(&row);
        index.apply_suffix(start, rows).map_err(|_| invalid())?;
        let claims = self.dispatch_affected(log, start, rows, &authorized)?;
        self.subscriptions.revision = event.rev;
        Ok(Some((event.rev, claims)))
    }
}

impl MemoryDependencies {
    /// Run on a dedicated worker with exclusive ownership of the event log.
    /// Persist the v2 checkpoint (including delivery_revision) and trusted
    /// source digest in commit, and return only after durable publication.
    /// Stop on any failure and recover from the previous durable checkpoint.
    pub async fn watch_iotadb(
        &mut self,
        address: std::net::SocketAddr,
        log: &mut EventLog,
        index: &MemoryIndex,
        mut resolve: impl FnMut(&str, &str, u64, &str) -> Result<MemoryRecord, AgentError>,
        mut authorize: impl FnMut(&str, &str, &EventLog) -> Result<BTreeSet<u64>, AgentError>,
        mut commit: impl FnMut(&MemoryDependencies, &EventLog) -> Result<(), AgentError>,
        mut running: impl FnMut() -> bool,
    ) -> Result<(), AgentError> {
        while running() {
            if self
                .poll_iotadb(
                    address,
                    self.delivery_revision(),
                    log,
                    index,
                    &mut resolve,
                    &mut authorize,
                )
                .await?
                .is_some()
            {
                commit(self, log)?;
            }
        }
        Ok(())
    }
}
