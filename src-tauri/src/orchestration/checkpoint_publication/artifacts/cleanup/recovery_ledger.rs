//! A durable reservation precedes the non-SQLite effect. An unpaired
//! reservation never enables another copy. Portable Agent snapshots strip
//! the whole artifact.retire.v1 namespace, including these local records.
use super::*;

const PREFIX: &str = "artifact.retire.v1.staged-copy.";
const POLICY: &str = "worktree.staged.private.v1";

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub operation: String,
    pub created: i64,
    source: String,
    content: String,
    pub stored: Option<Stored>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    pub at: i64,
    pub seal: String,
}

// Keep ordinary staged records byte-compatible. Each conflict side has
// a separate local slot, audit identity and source binding. No ledger key
// is ever used as a directory or as evidence for another side.
#[derive(Clone, Copy)]
pub(super) struct Slot<'a> {
    pub(super) tree: &'a str,
    pub(super) side: Option<ConflictSide>,
}
impl Slot<'_> {
    fn key(self) -> String {
        match self.side {
            Some(side) => format!(
                "artifact.retire.v1.conflict-copy.{}.{}",
                side.name(),
                self.tree
            ),
            None => format!("{PREFIX}{}", self.tree),
        }
    }
    fn policy(self) -> &'static str {
        if self.side.is_some() {
            "worktree.conflict.private.v1"
        } else {
            POLICY
        }
    }
    fn audit_id(self, s: &OrchestrationStore) -> Result<String> {
        match self.side {
            Some(side) => digest(&(self.policy(), s.generation(), self.tree, side)),
            None => digest(&(POLICY, s.generation(), self.tree)),
        }
    }
}

fn valid(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}

impl Record {
    fn approval(&self, slot: Slot<'_>) -> Result<String> {
        digest(&(
            slot.policy(),
            "authorized",
            &self.operation,
            &self.source,
            &self.content,
            self.created,
        ))
    }
    fn completion(&self, slot: Slot<'_>) -> Result<String> {
        digest(&(slot.policy(), "stored", self))
    }

    pub(super) fn load(
        s: &OrchestrationStore,
        slot: Slot<'_>,
        source: &str,
        now: i64,
    ) -> Result<Option<Self>> {
        let token = slot.audit_id(s)?;
        let saved: Option<(Option<String>, i64)> = s
            .conn
            .query_row(
                "SELECT CASE WHEN length(value_json)<=1024 THEN value_json END,updated_at
             FROM settings WHERE key=?1",
                [slot.key()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| changed())?;
        let count: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE operation_id=?1",
                [&token],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        let Some((raw, updated)) = saved else {
            return if count == 0 { Ok(None) } else { Err(changed()) };
        };
        let raw = raw.ok_or_else(changed)?;
        let row: Self = serde_json::from_str(&raw).map_err(|_| changed())?;
        if raw != json!(row).to_string()
            || source != row.source
            || !valid(&row.content)
            || !valid_token(&row.operation)
            || !(1..=now).contains(&row.created)
        {
            return Err(changed());
        }
        let paired = |kind: &str, seal: &str, at: i64| -> Result<bool> {
            s.conn
                .query_row(
                    "SELECT COUNT(*)=1 FROM audit_log WHERE operation_id=?1 AND policy=?2
                 AND actor='desktop:main' AND decision=?3 AND result=?4 AND created_at=?5",
                    params![token, slot.policy(), kind, seal, at],
                    |r| r.get(0),
                )
                .map_err(|_| changed())
        };
        let matched = match &row.stored {
            Some(receipt) => {
                count == 2
                    && receipt.at == updated
                    && (row.created..=now).contains(&receipt.at)
                    && valid(&receipt.seal)
                    && paired("stored", &row.completion(slot)?, receipt.at)?
            }
            None => count == 1 && row.created == updated,
        };
        if !matched || !paired("authorized", &row.approval(slot)?, row.created)? {
            return Err(changed());
        }
        Ok(Some(row))
    }

    fn persist(
        &self,
        s: &OrchestrationStore,
        slot: Slot<'_>,
        before: Option<&Record>,
        now: i64,
    ) -> Result<()> {
        if s.conn.is_autocommit() || Self::load(s, slot, &self.source, now)?.as_ref() != before {
            return Err(changed());
        }
        let key = slot.key();
        let raw = json!(self).to_string();
        let (decision, content, writes) = if let Some(prior) = before {
            let writes = s
                .conn
                .execute(
                    "UPDATE settings SET value_json=?1,updated_at=?2
                 WHERE key=?3 AND value_json=?4 AND updated_at=?5",
                    params![raw, now, key, json!(prior).to_string(), prior.created],
                )
                .map_err(|_| changed())?;
            ("stored", self.completion(slot)?, writes)
        } else {
            let writes = s
                .conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![key, raw, now],
                )
                .map_err(|_| changed())?;
            ("authorized", self.approval(slot)?, writes)
        };
        let log = s
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,?3,?4,?5)",
                params![slot.audit_id(s)?, slot.policy(), decision, content, now],
            )
            .map_err(|_| changed())?;
        if (writes, log) != (1, 1) || Self::load(s, slot, &self.source, now)?.as_ref() != Some(self)
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn reserve(
        s: &OrchestrationStore,
        slot: Slot<'_>,
        site: &Site,
        plan: &Plan,
        now: i64,
    ) -> Result<Self> {
        let row = Self {
            operation: plan.operation.clone(),
            created: now,
            source: site.source.clone(),
            content: plan.content.clone(),
            stored: None,
        };
        row.persist(s, slot, None, now)?;
        Ok(row)
    }

    pub(super) fn finish(
        &self,
        s: &OrchestrationStore,
        slot: Slot<'_>,
        seal: String,
        now: i64,
    ) -> Result<()> {
        if self.stored.is_some() {
            return Err(changed());
        }
        let mut next = self.clone();
        next.stored = Some(Stored { at: now, seal });
        next.persist(s, slot, Some(self), now)
    }

    pub(super) fn seal<'a>(&'a self, plan: &Plan) -> Result<&'a str> {
        if self.operation != plan.operation || self.content != plan.content {
            return Err(changed());
        }
        Ok(&self.stored.as_ref().ok_or_else(changed)?.seal)
    }
}
