//! Keep a single local observation and its audit entry together. Neither
//! record claims the checkout was removed or changes quarantine.
use super::*;

const PREFIX: &str = "artifact.retire.v1.retained.";
const POLICY: &str = "worktree.retained.v1";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Saved {
    stamp: String,
    review: String,
    pub time: i64,
    metadata: String,
    files: usize,
    bytes: u64,
    pub(super) locked: bool,
}

impl Saved {
    fn receipt(&self, item: &Item) -> Value {
        json!({"status":"kept","worktreeId":item.key,"taskId":item.task,
            "dispatchId":item.dispatch,"review":self.review,"quarantined":true,
            "cleanupPending":true,"filesChanged":false,"files":self.files,
            "bytes":self.bytes,"recordedAtMs":self.time,"gitLocked":self.locked})
    }

    pub(super) fn matches(&self, sample: &Sample) -> bool {
        self.files == sample.files && self.bytes == sample.bytes && self.metadata == sample.metadata
    }

    fn audit(&self, item: &Item) -> Result<String> {
        Ok(json!({"receipt":self.receipt(item),"binding":digest(self)?}).to_string())
    }
}

fn key(s: &OrchestrationStore, item: &Item) -> Result<String> {
    digest(&(POLICY, s.generation(), &item.key))
}

pub(super) fn load(s: &OrchestrationStore, item: &Item, now: i64) -> Result<Option<Saved>> {
    let existing = read(s, &format!("{PREFIX}{}", item.key))?;
    let mut query=s.conn.prepare(
        "SELECT result,created_at,actor,policy,decision FROM audit_log WHERE operation_id=?1 LIMIT 2"
    ).map_err(|_|changed())?;
    let records = query
        .query_map([key(s, item)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| changed())?;
    let Some(value) = existing else {
        return if records.is_empty() {
            Ok(None)
        } else {
            Err(changed())
        };
    };
    let saved: Saved = serde_json::from_value(value).map_err(|_| changed())?;
    let [(raw, time, actor, policy, decision)] = records.as_slice() else {
        return Err(changed());
    };
    if saved.stamp != item.stamp
        || !valid_token(&saved.review)
        || saved.time < item.created
        || saved.time > now
        || saved.files > MAX_ENTRIES
        || saved.bytes > MAX_BYTES
        || saved.metadata.len() != 64
        || !refs::oid(&saved.metadata)
        || *time != saved.time
        || actor != "desktop:main"
        || policy != POLICY
        || decision != "kept"
        || raw != &saved.audit(item)?
    {
        return Err(changed());
    }
    Ok(Some(saved))
}

pub(super) fn keep(
    s: &OrchestrationStore,
    item: &Item,
    probe: &Probe,
    sample: &Sample,
    review: &str,
    now: i64,
) -> Result<Value> {
    if s.conn.is_autocommit() || load(s, item, now)?.is_some() || !valid_token(review) {
        return Err(changed());
    }
    let record = Saved {
        stamp: item.stamp.clone(),
        review: review.into(),
        time: now,
        metadata: sample.metadata.clone(),
        files: sample.files,
        bytes: sample.bytes,
        locked: probe.locked,
    };
    let inserted=s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO NOTHING",
        params![format!("{PREFIX}{}",item.key),json!(record).to_string(),now]
    ).map_err(|_|changed())?;
    if inserted != 1 {
        return Err(changed());
    }
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            VALUES(?1,'desktop:main',?2,'kept',?3,?4)",
            params![key(s, item)?, POLICY, record.audit(item)?, now],
        )
        .map_err(|_| changed())?;
    // Return only the committed shape, never the local object names,
    // filesystem identities, path, hash list, branch or Git lock reason.
    let stored = load(s, item, now)?
        .filter(|current| current == &record)
        .ok_or_else(changed)?;
    Ok(stored.receipt(item))
}
