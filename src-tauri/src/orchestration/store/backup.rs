//! Publish only a complete, scrubbed SQLite snapshot. The destination is never
//! opened for writing until the staged copy is verified and ready to publish.
use super::{OrchestrationStore, now_ms};
use rusqlite::{Connection, OpenFlags, backup::StepResult, params};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

impl OrchestrationStore {
    /// Consistent online backup (§11.3 / AC-17). A domain approval is consumed
    /// inside a writer transaction: use a committed WAL reader in that case,
    /// not a backup loop on the connection holding the write transaction.
    pub fn backup_to_path(&self, destination: &Path) -> Result<(), String> {
        self.backup_to_path_with_digest(destination).map(|_| ())
    }

    pub(in crate::orchestration) fn backup_to_path_with_digest(
        &self,
        destination: &Path,
    ) -> Result<(u64, String), String> {
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("backup destination has no parent")?;
        let name = destination.file_name().ok_or("missing backup filename")?;
        fs::create_dir_all(parent).map_err(|e| format!("create backup directory: {e}"))?;
        let parent = parent
            .canonicalize()
            .map_err(|e| format!("resolve backup directory: {e}"))?;
        let destination = parent.join(name);
        match fs::symlink_metadata(&destination) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("inspect backup destination: {e}")),
            Ok(_) => return Err("backup destination already exists".into()),
        }
        let stage = super::snapshot::temporary(&parent, ".orchestration-backup-")?;
        let folder = stage.path().join("agent");
        let private = super::snapshot::Directory::create(&folder)?;
        let staged = folder.join("snapshot.db");
        drop(private.create_file(&staged)?);
        let pinned = super::snapshot::Pinned::existing(&staged)?;
        #[cfg(windows)]
        self.verify_database().map_err(|e| e.message_key)?;
        let mut target =
            Connection::open(&staged).map_err(|e| format!("open staged backup: {e}"))?;
        let committed;
        let source = if self.conn.is_autocommit() {
            &self.conn
        } else {
            let path = self
                .conn
                .path()
                .filter(|p| !p.is_empty())
                .ok_or("cannot snapshot an uncommitted in-memory writer")?;
            let path = Path::new(path);
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
                return Err("backup source is not a regular database file".into());
            }
            committed = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| format!("open committed database snapshot: {e}"))?;
            &committed
        };
        copy_snapshot(source, &mut target)?;
        #[cfg(windows)]
        self.verify_database().map_err(|e| e.message_key)?;
        pinned.verify()?;
        scrub_snapshot(&mut target, now_ms())?;
        target
            .close()
            .map_err(|(_, e)| format!("close verified backup: {e}"))?;
        pinned.verify()?;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&staged)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("flush backup: {e}"))?;
        let mut f = fs::File::open(&staged).map_err(|e| format!("open verified backup: {e}"))?;
        let mut hash = Sha256::new();
        let mut bytes = 0_u64;
        let mut buf = [0_u8; 64 * 1024];
        loop {
            let n = f
                .read(&mut buf)
                .map_err(|e| format!("hash verified backup: {e}"))?;
            if n == 0 {
                break;
            }
            bytes = bytes.checked_add(n as u64).ok_or("backup size overflow")?;
            hash.update(&buf[..n]);
        }
        drop(f);
        private.verify()?;
        pinned.verify()?;
        drop(pinned);
        let digest = hex::encode(hash.finalize());
        crate::filebrowser::local_ops::rename_no_replace(&staged, &destination)
            .map_err(|e| format!("publish verified backup: {e}"))?;
        Ok((bytes, digest))
    }
}

fn copy_snapshot(source: &Connection, target: &mut Connection) -> Result<(), String> {
    let backup = rusqlite::backup::Backup::new(source, target)
        .map_err(|e| format!("initialize sqlite backup: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if Instant::now() >= deadline {
            return Err("sqlite backup deadline exceeded".into());
        }
        match backup
            .step(256)
            .map_err(|e| format!("copy sqlite backup: {e}"))?
        {
            StepResult::Done => return Ok(()),
            StepResult::More => {}
            StepResult::Busy | StepResult::Locked => std::thread::sleep(Duration::from_millis(5)),
            _ => return Err("unexpected sqlite backup state".into()),
        }
    }
}

/// Also used on generation changes. Keep all historical outcomes but never
/// revive a scheduled action or a stale PR plan under the new authorization.
pub(super) fn suspend_automation(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "UPDATE automation_triggers SET enabled=0,next_at_ms=NULL,
            last_slot_sec=CASE WHEN blocked_slot_sec IS NULL THEN last_slot_sec
                ELSE MAX(COALESCE(last_slot_sec,blocked_slot_sec),blocked_slot_sec) END,
            blocked_slot_sec=NULL,blocked_reason=NULL;
         UPDATE webhook_deliveries SET state='expired' WHERE state IN ('blocked_credentials','blocked_budget');
         UPDATE pr_watches SET paused=1,pause_reason='backup_restore' WHERE terminated=0;
         UPDATE settings SET value_json=json_set(json_remove(value_json,'$.rotation'),'$.suspended',json('true'))
              WHERE key GLOB 'provider.choice.v1.*';
         DELETE FROM settings WHERE key GLOB 'race.commit.v1.*' OR key GLOB 'budget.restricted.joint.v1.*';
         DELETE FROM pr_revision_queue;"
    )
}

fn scrub_snapshot(target: &mut Connection, now: i64) -> Result<(), String> {
    let mode: String = target
        .query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))
        .map_err(|e| format!("isolate backup journal: {e}"))?;
    if !mode.eq_ignore_ascii_case("delete") {
        return Err("backup journal mode not isolated".into());
    }
    target
        .execute_batch("PRAGMA secure_delete=ON; PRAGMA foreign_keys=ON;")
        .map_err(|e| format!("configure backup redaction: {e}"))?;
    let tx = target
        .transaction()
        .map_err(|e| format!("begin backup redaction: {e}"))?;
    tx.execute_batch(
        "UPDATE idempotency_keys
          SET receipt_json=json_set(json_remove(receipt_json,'$.token','$.tokenOnce'),'$.tokenRedacted',json('true'))
          WHERE receipt_json IS NOT NULL AND (json_type(receipt_json,'$.token') IS NOT NULL OR json_type(receipt_json,'$.tokenOnce') IS NOT NULL);
         UPDATE idempotency_keys SET receipt_json='{\"domainReceiptRedacted\":true}'
          WHERE command='domain.execute' AND receipt_json IS NOT NULL;
         UPDATE approvals SET state='expired',version=version+1 WHERE consumed_at IS NULL AND state IN ('open','allowed');
         UPDATE approvals SET canonical_args_json=NULL;
         UPDATE approvals SET target_id='',preview_hash='',reason=NULL,action_binding_json=NULL,
            preview_json=json_object('scope','sqlite.table.metadata.once','redacted',json('true'))
            WHERE command='db.describe_table' AND (
                CASE WHEN json_valid(preview_json) THEN json_extract(preview_json,'$.scope')='sqlite.table.metadata.once'
                     ELSE 1 END
                OR EXISTS(SELECT 1 FROM audit_log l WHERE l.operation_id=approvals.id AND l.policy='sqlite.table.receipt.v1'));
         DELETE FROM audit_log WHERE policy='sqlite.table.receipt.v1';
         DELETE FROM audit_log WHERE policy='directory.access.v1';
         UPDATE external_mcp_write_ops SET content_text='';
         UPDATE settings SET value_json=json_set(value_json,'$.detached',json('true'))
          WHERE key GLOB 'worktree.cleanup.v1.*' AND json_valid(value_json);
         DELETE FROM settings WHERE key='retention.preview.v1' OR key GLOB 'retention.erased.v1.*' OR key GLOB 'document.undo.v1.*' OR key GLOB 'provider.slot.v1.*'
            OR key GLOB 'provider.rotation.schedule.v1.*' OR key GLOB 'provider.rotation.applied.v1.*'
            OR key GLOB 'provider.recheck.v1.*' OR key GLOB 'usage.import.v1.*' OR key GLOB 'document.expiry.v1.*' OR key='checkpoint.review.v1'
            OR key GLOB 'notes.owner.v1.*'
            OR key GLOB 'notes.owner.version.v1.*'
            OR key GLOB 'browser.profile.v1.*'
            OR key GLOB 'worktree.input.v1.*'
            OR key GLOB 'artifact.retire.v1.*' OR key GLOB 'checkpoint.intent.v1.*' OR key GLOB 'checkpoint.owned.v1.*'
            OR key GLOB 'acp.text.plan.v1.*' OR key GLOB 'model.plan.v1.*' OR key GLOB 'pty.plan.v1.*'
            OR key GLOB 'pty.exit.v1.*' OR key GLOB 'pty.interrupted.v1.*'
            OR key GLOB 'worker.session.plan.v1.*' OR key GLOB 'billing.inbox.v1.*'
            OR key GLOB 'directory.plan.v1.*' OR key GLOB 'git.branches.plan.v1.*'
            OR key GLOB 'budget.direct.limit.v1.*'
            OR key GLOB 'delegate.plan.v1.*' OR key IN ('model.route.v1','model.download.route.v1','worker.browser.route.v1','worker.session.route.v1','worker.ssh.route.v1','worker.storage.route.v1');
         DELETE FROM managed_history;
         DELETE FROM mobile_handovers;
         UPDATE idempotency_keys SET receipt_json=json_set(receipt_json,'$.nonce','')
           WHERE command='mobile.workspace.clone';
         UPDATE idempotency_keys SET
           receipt_json=json_set(receipt_json,'$.status','unknown','$.cleanupPending',json('true'))
           WHERE command='mobile.workspace.clone' AND state='in_flight';
         DELETE FROM pr_delivery WHERE phase='preview';"
    ).map_err(|e| format!("redact backup receipts: {e}"))?;
    tx.execute(
        "UPDATE p3_external_mcp_grants SET revoked_at_ms=?1 WHERE revoked_at_ms IS NULL",
        params![now],
    )
    .map_err(|e| format!("revoke backed up grants: {e}"))?;
    tx.execute(
        "UPDATE grants SET revoked_at=?1 WHERE revoked_at IS NULL",
        params![now],
    )
    .map_err(|e| format!("revoke backed up runtime grants: {e}"))?;
    super::super::history_index::scrub(&tx).map_err(|e| format!("redact search indexes: {e}"))?;
    super::super::worker_sessions::recover(&tx, now)
        .map_err(|_| "retire backed up session receipts".to_owned())?;
    suspend_automation(&tx).map_err(|e| format!("suspend backed up automation: {e}"))?;
    tx.execute("UPDATE runs SET state='frozen' WHERE state='active'", [])
        .map_err(|e| format!("freeze backed up runs: {e}"))?;
    tx.commit()
        .map_err(|e| format!("commit backup redaction: {e}"))?;
    target
        .execute_batch("VACUUM;")
        .map_err(|e| format!("compact scrubbed backup: {e}"))?;
    let check: String = target
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| format!("verify backup integrity: {e}"))?;
    if check != "ok" {
        return Err("backup integrity check failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_inside_writer_is_committed_scrubbed_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let store = OrchestrationStore::open(&dir.path().join("source.db"), "gen-1").unwrap();
        store.conn.execute_batch(
            r#"INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,state,receipt_json,expires_at,created_at)
             VALUES('gen-1','person','mcp.grant_create','r','a','applied','{"tokenOnce":"secret-only-once-r28"}',100,1);"#
        ).unwrap();
        store.conn.execute_batch(
            "INSERT INTO automation_triggers(id,kind,owner,project_id,timezone,schedule,config_json,enabled,updated_at_ms,blocked_slot_sec,blocked_reason)
             VALUES('t','webhook','person','p','UTC','* * * * *','{}',1,1,60,'budget');
             INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,payload_sha256,state)
             VALUES('d','t',1,'hash','blocked_budget');
             INSERT INTO settings(key,value_json,updated_at) VALUES ('race.commit.v1.d-1','{}',2);
             BEGIN IMMEDIATE; UPDATE automation_triggers SET schedule='uncommitted' WHERE id='t';"
        ).unwrap();
        let dest = dir.path().join("backups/staged.db");
        store.backup_to_path(&dest).unwrap();
        let original_bytes = fs::read(&dest).unwrap();
        assert!(
            !original_bytes
                .windows(b"secret-only-once-r28".len())
                .any(|w| w == b"secret-only-once-r28")
        );
        let copy = Connection::open(&dest).unwrap();
        for (connection, expected) in [(&copy, 0), (&store.conn, 1)] {
            let count: i64 = connection
                .query_row(
                    "SELECT count(*) FROM settings WHERE key='race.commit.v1.d-1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, expected);
        }
        let trigger:(String,i64,Option<i64>,Option<i64>)=copy.query_row("SELECT schedule,enabled,last_slot_sec,blocked_slot_sec FROM automation_triggers WHERE id='t'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
        assert_eq!(trigger, ("* * * * *".into(), 0, Some(60), None));
        assert_eq!(
            copy.query_row(
                "SELECT state FROM webhook_deliveries WHERE delivery_id='d'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "expired"
        );
        assert_eq!(
            store
                .conn
                .query_row(
                    "SELECT enabled FROM automation_triggers WHERE id='t'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        assert!(store.backup_to_path(&dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), original_bytes);
        store.conn.execute_batch("ROLLBACK").unwrap();
    }

    #[test]
    fn backup_redaction_failure_leaves_no_published_copy() {
        let dir = tempfile::tempdir().unwrap();
        let store = OrchestrationStore::open(&dir.path().join("source.db"), "gen-1").unwrap();
        store
            .conn
            .execute_batch("DROP TABLE external_mcp_write_ops;")
            .unwrap();
        let dest = dir.path().join("staged.db");
        assert!(store.backup_to_path(&dest).is_err());
        assert!(!dest.exists());
        assert!(!fs::read_dir(dir.path()).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".orchestration-backup-")
        }));
    }
}
