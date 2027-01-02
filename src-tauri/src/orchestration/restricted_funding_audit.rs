//! The human grant and its exact restricted-funding operation.
use super::*;

impl Funding {
    fn audit(&self, proof: Option<&str>) -> String {
        let mut view = json!({"operation":self.operation,"funding":hash(&json!(self).to_string())});
        if let Some(digest) = proof {
            view["jointReplacement"] = json!(digest);
        }
        view.to_string()
    }

    // One exact scoped decision; only its opaque commitment is public.
    // A legacy master is still readable, but cannot authenticate a swap.
    pub(super) fn verify_master(&self, s: &OrchestrationStore, at: i64) -> Result<Option<String>> {
        let mut statement = s
            .conn
            .prepare(
                "SELECT CASE WHEN actor='desktop:main' AND policy=?2 AND decision='confirmed'
             AND created_at=?3 AND length(CAST(result AS BLOB)) BETWEEN 1 AND 512 THEN result END
             FROM audit_log WHERE operation_id=?1 LIMIT 2",
            )
            .map_err(|_| reset_required())?;
        let rows = statement
            .query_map(params![self.operation, POLICY, at], |r| {
                r.get::<_, String>(0)
            })
            .map_err(|_| reset_required())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| reset_required())?;
        let [raw] = rows.as_slice() else {
            return Err(reset_required());
        };
        let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| reset_required())?;
        let anchor = value
            .get("jointReplacement")
            .map(|v| {
                v.as_str()
                    .filter(|v| replacement_receipt::valid_digest(v))
                    .ok_or_else(reset_required)
            })
            .transpose()?;
        if *raw != self.audit(anchor)
            || (anchor.is_none() && self.has_joint_fragments(s)?)
            || self
                .joint_replacement
                .as_deref()
                .is_some_and(|pending| Some(pending) != anchor)
        {
            return Err(reset_required());
        }
        Ok(anchor.map(str::to_owned))
    }

    pub(super) fn verify(&self, s: &OrchestrationStore, at: i64) -> Result<()> {
        if let Some(anchor) = self.verify_master(s, at)? {
            self.joint_receipt(s, at, &anchor)?;
        }
        Ok(())
    }

    pub(in crate::orchestration) fn record(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        at: i64,
    ) -> Result<String> {
        if s.conn.is_autocommit()
            || s.conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,'confirmed',?3,?4)",
                    params![
                        self.operation,
                        POLICY,
                        self.audit(self.joint_replacement.as_deref()),
                        at
                    ],
                )
                .map_err(|_| reset_required())?
                != 1
        {
            return Err(reset_required());
        }
        self.verify(s, at)?;
        let saved = latest(s, scope)?.ok_or_else(reset_required)?;
        if saved.raw != json!(self).to_string() || saved.at != at || saved.next != self.next {
            return Err(reset_required());
        }
        Ok(self.operation.clone())
    }
}
