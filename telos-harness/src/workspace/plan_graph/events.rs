use super::{err, Change, Coordinator, Result};
use serde::Serialize;
use std::{collections::BTreeSet, fs::File, io::ErrorKind};

#[derive(Debug, Serialize)]
pub struct PlanEvent {
    pub cursor: String,
    pub tasks: BTreeSet<String>,
    pub selection: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promotion: Option<String>,
    pub context: BTreeSet<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct EventPage {
    pub events: Vec<PlanEvent>,
    pub next: Option<String>,
}

impl Coordinator {
    /// Page graph journal frames without creating a journal, taking an exclusive
    /// lock, repairing a tail, or exposing another project’s cursor.
    pub fn plan_events(&self, after: Option<&str>, limit: usize) -> Result<EventPage> {
        if !(1..=100).contains(&limit) {
            return Err(err("graph limit must be between 1 and 100"));
        }
        let dir = self.scope_directory()?;
        let scope_key = dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| err("invalid plan event scope"))?;
        let offset = after
            .map(|cursor| {
                let (scope, offset) = cursor
                    .split_once(':')
                    .ok_or_else(|| err("invalid plan event cursor"))?;
                if scope != scope_key {
                    return Err(err("invalid plan event cursor"));
                }
                offset
                    .parse::<u64>()
                    .map_err(|_| err("invalid plan event cursor"))
            })
            .transpose()?;
        let mut page = EventPage {
            events: Vec::new(),
            next: after.map(str::to_owned),
        };
        let lock = match File::open(dir.join("writer.lock")) {
            Ok(lock) => lock,
            Err(e) if e.kind() == ErrorKind::NotFound && offset.is_none() => return Ok(page),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(err("invalid plan event cursor"))
            }
            Err(e) => return Err(err(e)),
        };
        lock.lock_shared().map_err(err)?;
        let path = dir.join("plan-graph-v1.log");
        let mut reader =
            match iotadb_log::reader::open_chunked_reader_at(&path, offset.unwrap_or(0)) {
                Ok(reader) => reader,
                Err(e) if e.kind() == ErrorKind::NotFound && offset.is_none() => return Ok(page),
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    return Err(err("invalid plan event cursor"))
                }
                Err(e) => return Err(err(e)),
            };
        if let Some(offset) = offset {
            let frame = reader
                .next_frame()
                .map_err(|_| err("invalid plan event cursor"))?;
            if frame.is_none_or(|frame| frame.offset != offset) {
                return Err(err("invalid plan event cursor"));
            }
        }
        while page.events.len() < limit {
            let Some(frame) = reader
                .next_frame()
                .map_err(|e| err(format!("invalid plan event journal: {e:?}")))?
            else {
                break;
            };
            let row: Change = wirefold::serde_bridge::from_msgpack(&frame.payload).map_err(err)?;
            if row.scope != self.scope || !(1..=super::SCHEMA).contains(&row.schema) {
                return Err(err("plan scope or schema mismatch"));
            }
            let cursor = format!("{scope_key}:{}", frame.offset);
            let tasks = row.tasks.into_iter().map(|task| task.spec.id).collect();
            page.events.push(PlanEvent {
                cursor: cursor.clone(),
                tasks,
                selection: row.selection.is_some(),
                promotion: row.promotion.map(|record| record.revision),
                context: row
                    .context
                    .removed
                    .into_iter()
                    .chain(row.context.put.into_iter().map(|entry| entry.id))
                    .collect(),
            });
            page.next = Some(cursor);
        }
        Ok(page)
    }
}
