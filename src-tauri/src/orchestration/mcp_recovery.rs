//! Reconcile the result of an interrupted file replacement without replaying it.
use super::contract::{ErrorCode, OrchestrationError};
use super::controlled_exec::resolve_contained_path;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::path::Path;

impl OrchestrationStore {
    pub(super) fn mark_mcp_unknown(
        &mut self,
        operation: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE external_mcp_write_ops SET state='unknown',content_text='',updated_at_ms=?2
            WHERE operation_id=?1 AND state='in_flight'",
                params![operation, now],
            )
            .map_err(|e| store_err("flag interrupted write", e))?;
        self.conn
            .execute(
                "UPDATE effects SET state='unknown',updated_at=?2
            WHERE operation_id=?1 AND state='dispatched'",
                params![operation, now],
            )
            .map_err(|e| store_err("flag interrupted effect", e))?;
        Ok(())
    }

    pub(super) fn reconcile_mcp_receipt(
        &mut self,
        operation: &str,
        confirmed: bool,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let row:Option<(String,String,String,String)>=self.conn.query_row(
            "SELECT approval_id,project_root,rel_path,content_sha256 FROM external_mcp_write_ops
             WHERE operation_id=?1 AND state='unknown'",[operation],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()
            .map_err(|e|store_err("read interrupted write",e))?;
        let Some((ticket, root, relative, expected)) = row else {
            return Ok(());
        };
        let uncertain =
            || OrchestrationError::new(ErrorCode::EffectUnknown, false, "orch.error.effectUnknown");
        let (state, bytes) = if confirmed {
            let root = Path::new(&root);
            if root.canonicalize().map_err(|_| uncertain())? != root {
                return Err(uncertain());
            }
            let path = resolve_contained_path(root, Path::new(&relative), true)?;
            if !path.is_file() {
                return Err(uncertain());
            }
            let mut file = std::fs::File::open(path).map_err(|_| uncertain())?;
            let mut hash = Sha256::new();
            let mut bytes = 0i64;
            let mut buffer = [0u8; 16384];
            loop {
                let count = std::io::Read::read(&mut file, &mut buffer).map_err(|_| uncertain())?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
                bytes += count as i64;
            }
            if hex::encode(hash.finalize()) != expected {
                return Err(uncertain());
            }
            ("applied", Some(bytes))
        } else {
            // A fresh approval is needed for any further write.
            ("cancelled", None)
        };
        self.conn
            .execute(
                "UPDATE approvals SET consumed_at=COALESCE(consumed_at,?2)
            WHERE id=?1",
                params![ticket, now],
            )
            .map_err(|e| store_err("close interrupted approval", e))?;
        self.conn.execute("UPDATE external_mcp_write_ops SET state=?2,content_text='',bytes_written=?3,updated_at_ms=?4
            WHERE operation_id=?1 AND state='unknown'",params![operation,state,bytes,now])
            .map_err(|e|store_err("close interrupted write",e))?;
        Ok(())
    }
}
