//! Model proxy choice, independent of billing and download preferences.
use super::{Result, denied};
pub(super) use crate::orchestration::https_route::{Choice, Route};
use crate::orchestration::{scheduler::store_err, store::OrchestrationStore};
use rusqlite::{OptionalExtension, params};

impl Choice {
    pub(super) fn saved(store: &OrchestrationStore) -> Result<Self> {
        let raw: Option<String> = store
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key='model.route.v1'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("read model proxy", e))?;
        let route: Self = raw
            .map(|v| serde_json::from_str(&v).map_err(|_| denied()))
            .transpose()?
            .unwrap_or_default();
        route.validate().map_err(|_| denied())?;
        Ok(route)
    }
    pub(super) fn save(&self, store: &OrchestrationStore, now: i64) -> Result<()> {
        self.validate().map_err(|_| denied())?;
        store.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES('model.route.v1',?1,?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![serde_json::to_string(self).map_err(|_|denied())?,now]
        ).map_err(|e|store_err("save model proxy",e))?;
        Ok(())
    }
}
