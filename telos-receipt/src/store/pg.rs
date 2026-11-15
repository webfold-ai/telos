//! Postgres backend (sqlx). Two tables: bodies are content-addressed per room,
//! decisions are an append-only pointer log. `migrate` is idempotent.

use super::{content_address, plain_name, Decision, Drawer, ReceiptStore, StoreError};
use sqlx::{PgPool, Row};

fn be(e: sqlx::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

fn to_i64(v: u64, what: &str) -> Result<i64, StoreError> {
    i64::try_from(v).map_err(|_| StoreError::Denied(format!("{what} {v} exceeds i64")))
}

pub struct PgReceiptStore {
    pool: PgPool,
}

impl PgReceiptStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Create the tables if they are missing. Serialised by a transaction-scoped
    /// advisory lock: concurrent `CREATE ... IF NOT EXISTS` from several processes
    /// can otherwise collide on the catalog.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(be)?;
        sqlx::query("SELECT pg_advisory_xact_lock(7455086120)")
            .execute(&mut *tx)
            .await
            .map_err(be)?;
        for ddl in [
            "CREATE TABLE IF NOT EXISTS telos_receipt_drawers (\
                id TEXT NOT NULL, room_id TEXT NOT NULL, title TEXT NOT NULL, \
                run_id TEXT NOT NULL, at BIGINT NOT NULL, len BIGINT NOT NULL, \
                body TEXT NOT NULL, PRIMARY KEY (room_id, id))",
            "CREATE INDEX IF NOT EXISTS telos_receipt_drawers_id ON telos_receipt_drawers (id)",
            "CREATE TABLE IF NOT EXISTS telos_receipt_decisions (\
                seq BIGSERIAL PRIMARY KEY, id TEXT NOT NULL, room_id TEXT NOT NULL, \
                kind TEXT NOT NULL, text TEXT NOT NULL, at BIGINT NOT NULL)",
            "CREATE INDEX IF NOT EXISTS telos_receipt_decisions_room ON telos_receipt_decisions (room_id, seq)",
        ] {
            sqlx::query(ddl).execute(&mut *tx).await.map_err(be)?;
        }
        tx.commit().await.map_err(be)
    }
}

impl ReceiptStore for PgReceiptStore {
    async fn put_drawer(
        &mut self,
        room_id: &str,
        title: &str,
        body: &str,
        run_id: &str,
        at: u64,
    ) -> Result<Drawer, StoreError> {
        plain_name(room_id, "room id")?;
        let id = content_address(body);
        let len = body.len() as u64;
        sqlx::query(
            "INSERT INTO telos_receipt_drawers (id, room_id, title, run_id, at, len, body) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (room_id, id) DO NOTHING",
        )
        .bind(&id)
        .bind(room_id)
        .bind(title)
        .bind(run_id)
        .bind(to_i64(at, "at")?)
        .bind(to_i64(len, "len")?)
        .bind(body)
        .execute(&self.pool)
        .await
        .map_err(be)?;
        Ok(Drawer {
            id,
            room_id: room_id.to_string(),
            title: title.to_string(),
            run_id: run_id.to_string(),
            at,
            len,
        })
    }

    async fn record_decision(
        &mut self,
        room_id: &str,
        kind: &str,
        text: &str,
        at: u64,
    ) -> Result<Decision, StoreError> {
        plain_name(room_id, "room id")?;
        let decision = Decision {
            id: format!("decision-{kind}-{at}"),
            kind: kind.to_string(),
            text: text.to_string(),
            at,
        };
        sqlx::query(
            "INSERT INTO telos_receipt_decisions (id, room_id, kind, text, at) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(&decision.id)
        .bind(room_id)
        .bind(kind)
        .bind(text)
        .bind(to_i64(at, "at")?)
        .execute(&self.pool)
        .await
        .map_err(be)?;
        Ok(decision)
    }

    async fn drawer_body(&self, drawer_id: &str) -> Result<String, StoreError> {
        let row = sqlx::query("SELECT body FROM telos_receipt_drawers WHERE id = $1 LIMIT 1")
            .bind(drawer_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(be)?;
        match row {
            Some(r) => r.try_get::<String, _>("body").map_err(be),
            None => Err(StoreError::NotFound(drawer_id.to_string())),
        }
    }

    async fn decisions(&self, room_id: &str) -> Result<Vec<Decision>, StoreError> {
        plain_name(room_id, "room id")?;
        let rows = sqlx::query(
            "SELECT id, kind, text, at FROM telos_receipt_decisions WHERE room_id = $1 ORDER BY seq",
        )
        .bind(room_id)
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        rows.iter()
            .map(|r| {
                Ok(Decision {
                    id: r.try_get("id").map_err(be)?,
                    kind: r.try_get("kind").map_err(be)?,
                    text: r.try_get("text").map_err(be)?,
                    at: u64::try_from(r.try_get::<i64, _>("at").map_err(be)?)
                        .map_err(|_| StoreError::Backend("negative at".into()))?,
                })
            })
            .collect()
    }
}
