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
    // These fields are omitted for old reservations and original receipts.
    // Never fill a missing witness by looking at the current directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flushed: Option<Flushed>,
    pub stored: Option<Stored>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    pub at: i64,
    pub seal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decision: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Flushed {
    pub at: i64,
    pub file: files::Witness,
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
    fn witnessed(&self, slot: Slot<'_>, written: &Flushed) -> Result<String> {
        digest(&(slot.policy(), "flushed", self.approval(slot)?, written))
    }

    fn updated(&self) -> i64 {
        self.stored
            .as_ref()
            .map(|x| x.at)
            .or_else(|| self.flushed.as_ref().map(|x| x.at))
            .unwrap_or(self.created)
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
        let mut expected = 1i64;
        let mut last = row.created;
        if let Some(written) = &row.flushed {
            if !(last..=now).contains(&written.at)
                || !valid(&written.file.seal)
                || !valid(&written.file.directory)
                || !paired("flushed", &row.witnessed(slot, written)?, written.at)?
            {
                return Err(changed());
            }
            last = written.at;
            expected += 1;
        }
        if let Some(receipt) = &row.stored {
            if !(last..=now).contains(&receipt.at)
                || !valid(&receipt.seal)
                || row
                    .flushed
                    .as_ref()
                    .is_some_and(|w| w.file.seal != receipt.seal)
                || !paired("stored", &row.completion(slot)?, receipt.at)?
            {
                return Err(changed());
            }
            expected += 1;
            if let Some(proof) = &receipt.decision {
                if row.flushed.is_none()
                    || !valid(proof)
                    || !paired("reconciled", proof, receipt.at)?
                {
                    return Err(changed());
                }
                expected += 1;
            }
        }
        if expected != count
            || row.updated() != updated
            || !paired("authorized", &row.approval(slot)?, row.created)?
        {
            return Err(changed());
        }
        // Wall-clock times may coincide. Require the corresponding local
        // audit sequence as well as each independently checked decision.
        if row.flushed.is_some() {
            let order: String = s
                .conn
                .query_row(
                    "SELECT group_concat(decision) FROM (
                   SELECT decision FROM audit_log WHERE operation_id=?1 ORDER BY id
                 )",
                    [&token],
                    |r| r.get(0),
                )
                .map_err(|_| changed())?;
            let required = match row.stored.as_ref() {
                None => "authorized,flushed",
                Some(stored) if stored.decision.is_some() => "authorized,flushed,stored,reconciled",
                Some(_) => "authorized,flushed,stored",
            };
            if order != required {
                return Err(changed());
            }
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
                    params![raw, now, key, json!(prior).to_string(), prior.updated()],
                )
                .map_err(|_| changed())?;
            if self.stored.is_some() {
                ("stored", self.completion(slot)?, writes)
            } else {
                (
                    "flushed",
                    self.witnessed(slot, self.flushed.as_ref().ok_or_else(changed)?)?,
                    writes,
                )
            }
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
        if let Some(proof) = self
            .stored
            .as_ref()
            .and_then(|receipt| receipt.decision.as_deref())
            && s.conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,'desktop:main',?2,'reconciled',?3,?4)",
                    params![slot.audit_id(s)?, slot.policy(), proof, now],
                )
                .map_err(|_| changed())?
                != 1
        {
            return Err(changed());
        }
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
            flushed: None,
            stored: None,
        };
        row.persist(s, slot, None, now)?;
        Ok(row)
    }

    // Commit the exact proof only after successful sync and readback. This
    // compare-and-swap is separate from both authorization and completion.
    pub(super) fn flushed(
        &self,
        s: &OrchestrationStore,
        slot: Slot<'_>,
        file: files::Witness,
        now: i64,
    ) -> Result<Self> {
        if self.flushed.is_some() || self.stored.is_some() || now < self.created {
            return Err(changed());
        }
        let mut next = self.clone();
        next.flushed = Some(Flushed { at: now, file });
        next.persist(s, slot, Some(self), now)?;
        Ok(next)
    }

    pub(super) fn finish(
        &self,
        s: &OrchestrationStore,
        slot: Slot<'_>,
        now: i64,
        decision: Option<String>,
    ) -> Result<Self> {
        let prior = self.flushed.as_ref().ok_or_else(changed)?;
        if self.stored.is_some() || prior.at > now {
            return Err(changed());
        }
        let mut next = self.clone();
        next.stored = Some(Stored {
            at: now,
            seal: prior.file.seal.clone(),
            decision,
        });
        next.persist(s, slot, Some(self), now)?;
        Ok(next)
    }

    pub(super) fn verify_existing(
        &self,
        home: &files::Home,
        plan: &Plan,
        body: &[u8],
        pending: bool,
    ) -> Result<()> {
        if self.operation != plan.operation
            || self.content != plan.content
            || self.stored.is_some() == pending
            || plan.bytes != body.len()
        {
            return Err(changed());
        }
        if let Some(flushed) = &self.flushed {
            return home.verify_witness(&self.operation, body, &flushed.file);
        }
        // Old completed copies keep their old identity check. An older
        // reservation without a witness cannot take this branch.
        let stored = self.stored.as_ref().ok_or_else(changed)?;
        home.verify(&self.operation, body, &stored.seal)
    }
}
