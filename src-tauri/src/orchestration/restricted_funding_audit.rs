//! The human grant and its exact restricted-funding operation.
use super::*;

impl Funding {
    fn audit(&self) -> String {
        json!({"operation":self.operation,"funding":hash(&json!(self).to_string())}).to_string()
    }

    pub(super) fn verify_master(&self, s: &OrchestrationStore, at: i64) -> Result<()> {
        let valid:bool=s.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2 AND decision='confirmed'
             AND result=?3 AND created_at=?4 THEN 1 END)=1 FROM audit_log WHERE operation_id=?1",
            params![self.operation,POLICY,self.audit(),at],|r|r.get(0),
        ).map_err(|_|reset_required())?;
        if !valid {
            return Err(reset_required());
        }
        Ok(())
    }

    pub(super) fn verify(&self, s: &OrchestrationStore, at: i64) -> Result<()> {
        self.verify_master(s, at)?;
        self.joint_seats(s, at)?;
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
                    params![self.operation, POLICY, self.audit(), at],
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
