//! A directory decision only narrows an existing task grant. A legacy
//! reader compares the complete old approval and therefore also refuses
//! these replacement records. Neither names nor paths go in this journal.
use super::*;
use crate::orchestration::scheduler::store_msg_err;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const POLICY: &str = "directory.access.v1";
const ACTOR: &str = "desktop:main";

pub(super) fn digest(data: Value) -> String {
    hex::encode(Sha256::digest(data.to_string().as_bytes()))
}

pub(super) fn valid(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

fn operation(task: &str) -> String {
    format!("directory.limit:{task}")
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Restriction {
    pub(super) path: String,
    pub(super) entries: usize,
    pub(super) snapshot: String,
    pub(super) lease: String,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Mark {
    operation: String,
    original: String,
    prior: String,
    at: i64,
    dispatch: String,
    authorization: String,
    exact: Option<Restriction>,
}

impl Mark {
    fn decision(&self) -> &'static str {
        if self.exact.is_some() {
            "restricted"
        } else {
            "withdrawn"
        }
    }

    fn validate(&self, entry: &Record, now: i64) -> Result<()> {
        if !valid(&self.operation)
            || self.original != entry.original
            || self.prior != entry.receipt
            || !valid(&self.authorization)
            || !valid(&self.dispatch)
            || self.at < entry.recorded()
            || self.at > now
            || entry.withdrawn()
            || self.exact.as_ref().is_some_and(|one| {
                entry.last.is_some()
                    || one.entries > 32
                    || !valid(&one.path)
                    || !valid(&one.lease)
                    || !valid(&one.snapshot)
            })
        {
            return Err(denied());
        }
        Ok(())
    }

    fn data(&self) -> String {
        // Include an explicit marker even for full withdrawal. A stripped
        // record cannot compare equal to the original directory plan.
        json!({"directoryLimitVersion":1,"mark":self}).to_string()
    }

    fn projection(&self) -> Value {
        json!({"desktopOnly":true,"decision":self.decision(),
            "receipt":digest(json!([POLICY,self]))})
    }
}

#[derive(PartialEq, Eq)]
pub(in crate::orchestration::file_stat) struct Record {
    approved_at: i64,
    original: String,
    revision: i64,
    last: Option<Mark>,
    raw: String,
    pub(super) receipt: String,
}

impl Record {
    pub(super) fn recorded(&self) -> i64 {
        self.last
            .as_ref()
            .map_or(self.approved_at, |change| change.at)
    }

    pub(super) fn state(&self) -> &'static str {
        self.last.as_ref().map_or("plan", Mark::decision)
    }

    pub(super) fn withdrawn(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|change| change.exact.is_none())
    }

    pub(super) fn restriction(&self) -> Option<(&str, &Restriction)> {
        let m = self.last.as_ref()?;
        Some((&m.operation, m.exact.as_ref()?))
    }

    fn advance(&mut self, change: Mark) {
        self.raw = change.data();
        self.receipt = digest(json!([POLICY, change]));
        self.last = Some(change);
        self.revision += 1;
    }

    pub(in crate::orchestration::file_stat) fn load(
        s: &OrchestrationStore,
        target: &unix::Target,
        now: i64,
    ) -> Result<Self> {
        let (raw, expected, approved_at): (String, String, i64) = s
            .conn
            .query_row(
                "SELECT s.value_json,json_object('generation',?3,'run',t.run_id,'agent',t.agent_id,
                'scope',t.requested_scope_json,'project',r.project_id,'base',r.base_ref,
                'repo',r.pinned_repo_root,'commit',r.pinned_base_commit),s.updated_at
             FROM tasks t JOIN runs r ON r.id=t.run_id
             JOIN settings s ON s.key='directory.plan.v1.'||t.id
             WHERE t.id=?1 AND r.id=?2 AND t.parent_task_id IS NULL
               AND json_extract(t.spec_json,'$.planOnly')=0
               AND json_extract(t.spec_json,'$.approvedAtMs')=s.updated_at",
                params![target.task, target.run, s.generation()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| denied())?;
        let original = digest(json!([
            POLICY,
            s.generation(),
            target.task,
            approved_at,
            expected
        ]));
        let mut record = Self {
            approved_at,
            receipt: original.clone(),
            original,
            revision: 0,
            last: None,
            raw: expected,
        };
        let id = operation(&target.task);
        let mut events=s.conn.prepare(
            "SELECT event_type,revision,created_at,projection_json FROM events
             WHERE generation=?1 AND entity_id=?2 AND run_id=?3 AND event_type='approval.directory_access'
             ORDER BY seq LIMIT 3"
        ).map_err(|_|denied())?;
        let mut updates = events
            .query(params![s.generation(), id, target.run])
            .map_err(|_| denied())?;
        let mut q = s
            .conn
            .prepare(
                "SELECT actor,decision,result,created_at FROM audit_log
             WHERE operation_id=?1 AND policy=?2 ORDER BY id LIMIT 3",
            )
            .map_err(|_| denied())?;
        let mut items = q.query(params![id, POLICY]).map_err(|_| denied())?;
        while let Some(item) = items.next().map_err(|_| denied())? {
            let text: String = item.get(2).map_err(|_| denied())?;
            if text.len() > 2048 || record.revision >= 2 {
                return Err(denied());
            }
            let change: Mark = serde_json::from_str(&text).map_err(|_| denied())?;
            change.validate(&record, now)?;
            let event = updates.next().map_err(|_| denied())?.ok_or_else(denied)?;
            if item.get::<_, String>(0).map_err(|_| denied())? != ACTOR
                || item.get::<_, String>(1).map_err(|_| denied())? != change.decision()
                || item.get::<_, i64>(3).map_err(|_| denied())? != change.at
                || event.get::<_, i64>(1).map_err(|_| denied())? != record.revision + 1
                || event.get::<_, i64>(2).map_err(|_| denied())? != change.at
                || event.get::<_, String>(3).map_err(|_| denied())?
                    != change.projection().to_string()
            {
                return Err(denied());
            }
            record.advance(change);
        }
        if raw != record.raw || updates.next().map_err(|_| denied())?.is_some() {
            return Err(denied());
        }
        Ok(record)
    }

    pub(super) fn submit(
        &self,
        s: &mut OrchestrationStore,
        target: &unix::Target,
        operation_id: &str,
        authorization: &str,
        exact: Option<Restriction>,
        now: i64,
    ) -> Result<Self> {
        let update = Mark {
            operation: operation_id.into(),
            original: self.original.clone(),
            prior: self.receipt.clone(),
            at: now,
            dispatch: digest(json!([operation_id, target.dispatch, target.epoch])),
            authorization: authorization.into(),
            exact,
        };
        update.validate(self, now)?;
        let id = operation(&target.task);
        let written=s.conn.execute(
            "UPDATE settings SET value_json=?1 WHERE key='directory.plan.v1.'||?2 AND value_json=?3 AND updated_at=?4",
            params![update.data(),target.task,self.raw,self.approved_at]
        ).map_err(|_|denied())?;
        if written != 1 {
            return Err(denied());
        }
        let changed=s.conn.execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![id,ACTOR,POLICY,update.decision(),json!(update).to_string(),now]
        ).map_err(|_|denied())?;
        if changed != 1 {
            return Err(denied());
        }
        s.append_event(
            Some(&target.run),
            &id,
            self.revision + 1,
            "approval.directory_access",
            &update.projection(),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        let after = Self::load(s, target, now)?;
        if after.last.as_ref() != Some(&update) || after.revision != self.revision + 1 {
            return Err(denied());
        }
        Ok(after)
    }
}

impl Record {
    pub(super) fn matches(&self, authority: &str, target: &unix::Target) -> bool {
        self.last.as_ref().is_some_and(|mark| {
            mark.authorization == authority
                && mark.dispatch == digest(json!([mark.operation, target.dispatch, target.epoch]))
        })
    }
}
