//! Keep a single local observation and its audit entry together. Neither
//! record claims the checkout was removed or changes quarantine.
use super::*;
use crate::orchestration::git_branch_read::retained::Linked;

const PREFIX: &str = "artifact.retire.v1.retained.";
const POLICY: &str = "worktree.retained.v1";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Saved {
    stamp: String,
    review: String,
    pub time: i64,
    metadata: String,
    pub(super) files: usize,
    pub(super) bytes: u64,
    pub(super) locked: bool,
    // Older records keep their original serialized shape and audit digest.
    // They cannot prove the old management parent or the pointer identity.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub(super) linked: Option<Linked>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    checkpoint: Option<TreeObservation>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeObservation {
    time: i64,
    content: String,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl Saved {
    fn receipt(&self, item: &Item) -> Value {
        let mut result = json!({"status":"kept","worktreeId":item.key,"taskId":item.task,
            "dispatchId":item.dispatch,"review":self.review,"quarantined":true,
            "cleanupPending":true,"filesChanged":false,"files":self.files,
            "bytes":self.bytes,"recordedAtMs":self.time,"gitLocked":self.locked});
        if let Some(proof) = &self.checkpoint {
            result["checkpointAtMs"] = json!(proof.time);
            result["gitStatusChecked"] = json!(false);
        }
        result
    }

    pub(super) fn matches(&self, sample: &Sample) -> bool {
        self.files == sample.files
            && self.bytes == sample.bytes
            && self.metadata == sample.metadata
            && self
                .checkpoint
                .as_ref()
                .is_none_or(|p| p.content == sample.content)
    }

    pub(super) fn exact(&self, s: &OrchestrationStore, id: &str) -> Result<bool> {
        s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3)",
            params![format!("{PREFIX}{id}"),json!(self).to_string(),self.time],
            |r|r.get(0),
        ).map_err(|_|changed())
    }

    fn audit(&self, item: &Item) -> Result<String> {
        Ok(json!({"receipt":self.receipt(item),"binding":digest(self)?}).to_string())
    }
}

fn key(s: &OrchestrationStore, item: &Item) -> Result<String> {
    digest(&(POLICY, s.generation(), &item.key))
}

pub(super) fn load(
    s: &OrchestrationStore,
    item: &Item,
    now: i64,
    checkpoint: Option<i64>,
) -> Result<Option<Saved>> {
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
        || saved.checkpoint.as_ref().map(|v| v.time) != checkpoint
        || saved.checkpoint.as_ref().is_some_and(|v| {
            saved.linked.is_some() || !refs::oid(&v.content) || v.content.len() != 64
        })
        || (checkpoint.is_some() && !saved.exact(s, &item.key)?)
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
    candidate: &Candidate,
    probe: &Probe,
    sample: &Sample,
    review: &str,
    now: i64,
) -> Result<Value> {
    let item = &candidate.item;
    let checkpoint = candidate.artifact.as_ref().map(|row| row.preserved);
    if s.conn.is_autocommit()
        || !candidate.matches(sample)?
        || load(s, item, now, checkpoint)?.is_some()
        || !valid_token(review)
    {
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
        linked: checkpoint.is_none().then(|| probe.linked.clone()),
        checkpoint: checkpoint.map(|time| TreeObservation {
            time,
            content: sample.content.clone(),
        }),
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
    let stored = load(s, item, now, checkpoint)?
        .filter(|current| current == &record)
        .ok_or_else(changed)?;
    Ok(stored.receipt(item))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r606_legacy_retention_keeps_its_original_audit_shape_and_gains_no_inferred_link() {
        let raw = r#"{"stamp":"a","review":"b","time":42,"metadata":"c","files":2,"bytes":20,"locked":false}"#;
        let original: Saved = serde_json::from_str(raw).unwrap();
        assert!(original.linked.is_none());
        assert_eq!(serde_json::to_string(&original).unwrap(), raw);
        for injected in [
            Value::Null,
            json!({}),
            json!({"directory":"1:2","checkout":"digest","extra":true}),
        ] {
            let mut current = json!(original);
            current["linked"] = injected;
            assert!(serde_json::from_value::<Saved>(current).is_err());
        }
    }
}
