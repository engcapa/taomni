//! This ledger records authorizations only. It is deliberately incapable
//! of replaying an interrupted Notes operation. A matching Notes receipt
//! on the original file is required before reporting either effect.
use super::*;
use crate::notes::db::NoteItem;
use rusqlite::params;

const PREFIX: &str = "notes.owner.v1.";
const POLICY: &str = "notes.owner.write.v1";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Grant {
    pub operation: String,
    pub created_by: String,
    pub at: i64,
    scope: String,
    version: String,
}

impl Grant {
    pub fn new(plan: &Plan, note: &NoteItem) -> Result<Self> {
        Ok(Self {
            operation: plan.operation.clone(),
            created_by: plan.created_by.clone(),
            at: now_ms(),
            scope: plan.db.scope.clone(),
            // Note IDs come from the native Notes creator. They are never
            // client inputs or visible in the Agent ledger and backup.
            version: digest(&("taomni.notes.item.v1", &plan.operation, note))?,
        })
    }

    pub fn creates(&self) -> bool {
        self.operation == self.created_by
    }

    pub fn matches(&self, note: &NoteItem) -> Result<bool> {
        Ok(self.version == digest(&("taomni.notes.item.v1", &self.operation, note))?)
    }

    pub fn binding(&self) -> Result<String> {
        digest(&(POLICY, self))
    }
    fn key(&self) -> String {
        format!("{PREFIX}{}", self.operation)
    }
    fn audit(&self) -> Result<String> {
        Ok(json!({"action":"notes.write","local":true,
            "kind":if self.creates(){"create"}else{"archive"},
            "binding":self.binding()?})
        .to_string())
    }

    pub fn require(&self, store: &OrchestrationStore, scope: &str) -> Result<()> {
        if !uuid(&self.operation)
            || !uuid(&self.created_by)
            || self.scope != scope
            || self.at <= 0
            || self.at > now_ms()
            || self.version.len() != 64
            || !self.version.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(denied());
        }
        let paired:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3)
             AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=?4)=1
             AND EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?4 AND actor='desktop:main'
              AND policy=?5 AND decision='authorized' AND result=?6 AND created_at=?3)",
            params![self.key(),json!(self).to_string(),self.at,self.operation,POLICY,self.audit()?],
            |r|r.get(0)).map_err(|_|denied())?;
        if !paired {
            return Err(denied());
        }
        Ok(())
    }

    pub fn save(&self, store: &OrchestrationStore) -> Result<()> {
        if store.conn.is_autocommit() {
            return Err(denied());
        }
        store
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES (?1,?2,?3)",
                params![self.key(), json!(self).to_string(), self.at],
            )
            .map_err(|_| denied())?;
        store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,'authorized',?3,?4)",
                params![self.operation, POLICY, self.audit()?, self.at],
            )
            .map_err(|_| denied())?;
        self.require(store, &self.scope)
    }

    pub fn load(store: &OrchestrationStore, scope: &str, operation: &str) -> Result<Self> {
        if !uuid(operation) {
            return Err(denied());
        }
        let raw: String = store
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1 AND length(value_json)<1024",
                [format!("{PREFIX}{operation}")],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        let saved: Self = serde_json::from_str(&raw).map_err(|_| denied())?;
        if saved.operation != operation {
            return Err(denied());
        }
        saved.require(store, scope)?;
        Ok(saved)
    }
}

pub(super) fn history(ctx: &Context<'_>, after: Option<&str>) -> Result<Value> {
    let db = Database::open(ctx)?;
    let store = ctx.owner.store_guard()?;
    let end = after
        .map(|id| Grant::load(&store, &db.scope, id))
        .transpose()?;
    let mut query = store
        .conn
        .prepare(
            "SELECT key FROM settings WHERE key GLOB 'notes.owner.v1.*'
         AND (updated_at<?1 OR (updated_at=?1 AND key<?2))
         ORDER BY updated_at DESC,key DESC LIMIT 11",
        )
        .map_err(|_| denied())?;
    let names = query
        .query_map(
            params![
                end.as_ref().map_or(i64::MAX, |a| a.at),
                end.as_ref().map(Grant::key)
            ],
            |r| r.get::<_, String>(0),
        )
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| denied())?;
    let mut rows = Vec::new();
    for key in names.iter().take(10) {
        let id = key.strip_prefix(PREFIX).ok_or_else(denied)?;
        let record = Grant::load(&store, &db.scope, id)?;
        let status = effect::state(&db, &store, &record)?;
        rows.push(json!({
            "operationId":record.operation,"createdBy":record.created_by,"authorizedAtMs":record.at,
            "state":status
        }));
    }
    db.current(ctx)?;
    Ok(json!({"status":"history","items":rows,"more":names.len()>10}))
}
