//! The Agent journal attests to consent, never to a completed library
//! write. A lost reply is checked by rereading both exact rows and this
//! receipt under the original subscription. Nothing here grants access.
use super::*;
use rusqlite::params;

pub(super) const POLICY: &str = "session.library_copy.v1";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Receipt {
    pub operation_id: String,
    pub copy_id: String,
    pub issued_at_ms: i64,
    pub binding: String,
}

impl Receipt {
    pub(super) fn issue(pair: &Pair, db: &Database, client: &Client<'_>) -> Result<Self> {
        let mut receipt = Self {
            operation_id: Uuid::new_v4().to_string(),
            copy_id: Uuid::new_v4().to_string(),
            issued_at_ms: now_ms(),
            binding: String::new(),
        };
        receipt.binding = pair.bind(&receipt, &db.scope, client)?;
        Ok(receipt)
    }

    pub(super) fn check(&self, pair: &Pair, db: &Database, client: &Client<'_>) -> Result<()> {
        if !uuid(&self.operation_id)
            || !uuid(&self.copy_id)
            || self.operation_id == self.copy_id
            || self.binding.len() != 64
            || !(1..=now_ms()).contains(&self.issued_at_ms)
            || pair.bind(self, &db.scope, client)? != self.binding
        {
            return Err(denied());
        }
        pair.source(db)
    }

    fn result(&self) -> String {
        json!({"action":DUPLICATE,"binding":self.binding,"purposeConfirmed":true,
            "copyConfirmed":true,"localOnly":true,"workerGrant":false})
        .to_string()
    }

    pub(super) fn record(&self, store: &OrchestrationStore) -> Result<()> {
        let at = now_ms();
        if store.conn.is_autocommit() || !(self.issued_at_ms..self.issued_at_ms + TTL).contains(&at)
        {
            return Err(denied());
        }
        let n = store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT ?1,'desktop:main',?2,'authorized',?3,?4
             WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
                params![self.operation_id, POLICY, self.result(), at],
            )
            .map_err(|_| denied())?;
        if n != 1 {
            return Err(denied());
        }
        self.require(store)
    }

    pub(super) fn require(&self, store: &OrchestrationStore) -> Result<()> {
        let exact: bool = store
            .conn
            .query_row(
                "SELECT COUNT(*)=1 AND
               SUM(CASE WHEN actor='desktop:main' AND policy=?2 AND decision='authorized'
                 AND result=?3 AND created_at>=?4 AND created_at<?5 AND created_at<=?6
                 THEN 1 ELSE 0 END)=1
             FROM audit_log WHERE operation_id=?1",
                params![
                    self.operation_id,
                    POLICY,
                    self.result(),
                    self.issued_at_ms,
                    self.issued_at_ms + TTL,
                    now_ms()
                ],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }
}
