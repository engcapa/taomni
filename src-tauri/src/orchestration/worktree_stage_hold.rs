//! A worktree checkpoint records the bytes on disk. A second staged
//! version at the same path cannot be removed on the strength of that
//! checkpoint. Never expose file names or raw status in the ledger.
use super::*;
use std::collections::BTreeSet;

fn classification(status: &[u8]) -> Option<bool> {
    if status.is_empty() {
        return Some(false);
    }
    let mut seen = BTreeSet::new();
    let mut records = status.strip_suffix(&[0])?.split(|b| *b == 0);
    let mut overlap = false;
    while let Some(row) = records.next() {
        let [x, y, b' ', path @ ..] = row else {
            return None;
        };
        if path.is_empty() || seen.len() >= 65_536 {
            return None;
        }
        if !seen.insert(path) {
            // A staged deletion can reappear as an untracked file.
            overlap = true;
        }
        match (*x, *y) {
            (b'?', b'?') | (b'!', b'!') => {}
            (b' ', b'M' | b'D' | b'T' | b'A' | b'R' | b'C') => {}
            (b'M' | b'D' | b'T' | b'A' | b'R' | b'C', b' ') => {}
            (b'M' | b'A' | b'T' | b'R' | b'C', b'M' | b'D' | b'T') => overlap = true,
            _ => return None,
        }
        // NUL-delimited rename/copy records have a second raw name.
        // An original name that resembles a status is still just a name.
        if matches!(*x, b'R' | b'C') || matches!(*y, b'R' | b'C') {
            let source = records.next()?;
            if source.is_empty() || source == path {
                return None;
            }
            if (*x == b'R' || *y == b'R') && !seen.insert(source) {
                overlap = true;
            }
        }
    }
    Some(overlap)
}

pub(super) fn reason(status: &[u8]) -> Option<&'static str> {
    match classification(status) {
        Some(false) => None,
        Some(true) => Some("overlap"),
        None => Some("unresolved"),
    }
}

// Within the original reservation transaction, bind the decision to
// this precise checkout and permanently withhold a removal receipt.
pub(super) fn mark(
    store: &OrchestrationStore,
    id: &str,
    row: &Checkout,
    pending: &str,
    why: &str,
) -> Result<String, OrchestrationError> {
    let changed = || conflict("orch.error.worktreeQuarantined");
    if !matches!(why, "overlap" | "unresolved") {
        return Err(changed());
    }
    let mut data: serde_json::Value = serde_json::from_str(pending).map_err(|_| changed())?;
    if data["generation"] != store.generation()
        || data["dispatch"] != row.owner
        || data["state"] != "pending"
        || data.get("stageHold").is_some()
    {
        return Err(changed());
    }
    data["stageHold"] = json!(why);
    let raw = data.to_string();
    let op = data["id"].as_str().ok_or_else(changed)?;
    let updated=store.conn.execute(
        "UPDATE settings SET value_json=?1 WHERE key='worktree.cleanup.v1.'||?2 AND value_json=?3",
        params![raw,id,pending]).map_err(|_|changed())?;
    let isolated=store.conn.execute(
        "UPDATE worktrees SET quarantined=1 WHERE id=?1 AND owner_dispatch_id=?2 AND task_id=?3
         AND branch=?4 AND worktree_path=?5 AND repo_root=?6 AND base_commit=?7 AND setup_digest IS ?8 AND quarantined=0",
        params![id,row.owner,row.task,row.branch,row.path,row.repo,row.base,row.setup]).map_err(|_|changed())?;
    let audit = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'core:worktree','worktree.staging.hold.v1','quarantined',?2,updated_at
         FROM settings WHERE key='worktree.cleanup.v1.'||?3 AND value_json=?4
          AND NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![op, why, id, raw],
        )
        .map_err(|_| changed())?;
    if (updated, isolated, audit) != (1, 1, 1) {
        return Err(changed());
    }
    Ok(raw)
}

// A failed ledger transaction must not authorize a later attempt.
// Recheck the exact original row so a concurrent reassignment is never
// quarantined on behalf of the previous owner. No filesystem fallback.
pub(super) fn isolate(service: &OrchestrationService, id: &str, row: &Checkout) {
    let _ = service.commit(|s|{
        if checkout(s,id)?!=*row {return Err(conflict("orch.error.worktreeStillOwned"));}
        s.conn.execute("UPDATE worktrees SET quarantined=1 WHERE id=?1 AND owner_dispatch_id=?2 AND quarantined=0",
            params![id,row.owner]).map_err(|e|store_err("hold interrupted staged checkout",e))?;
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r741_status_preserves_plain_staged_or_unstaged_and_distinct_changes() {
        for clean in [
            &b""[..],
            b"?? scratch\0",
            b"!! ignored\0",
            b" M guide.txt\0",
            b"A  guide.txt\0",
            b"M  a\0 D b\0?? c\0",
            b"C  copy\0base\0 M base\0",
            b"R  target\0MM this is the old file name\0",
            b" R next\0source\0",
            b"D  removed\0",
            b"T  renamed\0",
        ] {
            assert_eq!(reason(clean), None);
        }
    }
    #[test]
    fn r741_status_stops_dual_versions_rename_sources_and_reappearing_deletions() {
        for status in [
            &b"MM guide.txt\0"[..],
            b"AM staged\0",
            b"MD guide.txt\0",
            b"AD new\0",
            b"MT x\0",
            b"RD target\0source\0",
            b"CM copy\0source\0",
            b"R  target\0source\0?? source\0",
            b"D  a\0?? a\0",
            b"?? a\0D  a\0",
            b"MM file\nwith\nnewlines\0",
        ] {
            assert_eq!(reason(status), Some("overlap"));
        }
        for unresolved in [
            &b"UU guide.txt\0"[..],
            b"AA new\0",
            b"DD old\0",
            b"DU x\0",
            b"AU x\0",
            b"R  target\0",
            b"R  same\0same\0",
            b"M  \0",
            b"XX x\0",
            b"abc\0",
            b" M no-terminator",
            b"?? text\0\0",
        ] {
            assert_eq!(reason(unresolved), Some("unresolved"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn r741_one_hold_and_audit_survive_repeat_calls_and_cannot_be_finished_as_removal() {
        use crate::orchestration::worktree_mgr::tests::{
            mark_dispatch_settled, setup_settled_dispatch,
        };
        let service = OrchestrationService::open_in_memory("generation").unwrap();
        let (run, task, owner) = setup_settled_dispatch(&service, Path::new("repo"));
        service.commit(|s|{
            s.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,owner_dispatch_id,repo_root,worktree_path,branch,base_commit,created_at)
                 VALUES('w',?1,?2,?3,'repo','checkout','taomni/fixture','oid',1)",params![run,task,owner]).unwrap();
            Ok(())
        }).unwrap();
        mark_dispatch_settled(&service, &owner);
        let row = service.commit(|s| checkout(s, "w")).unwrap();
        let held = service
            .commit(|s| {
                let pending = reserve(s, "w", &row, "fp")?;
                mark(s, "w", &row, &pending, "overlap")
            })
            .unwrap();
        assert!(service.commit(|s| finish(s, "w", &held)).is_err());
        assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_err());
        let store = service.store_guard().unwrap();
        assert!(checkout(&store, "w").is_err());
        let (text,reason,quarantine):(String,String,bool)=store.conn.query_row(
            "SELECT c.value_json,a.result,w.quarantined FROM worktrees w JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
             JOIN audit_log a ON a.operation_id=json_extract(c.value_json,'$.id') AND a.created_at=c.updated_at
             WHERE w.id='w' AND a.actor='core:worktree' AND a.policy='worktree.staging.hold.v1' AND a.decision='quarantined'",
            [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(text, held);
        assert_eq!(reason, "overlap");
        assert!(quarantine);
        assert!(!held.contains("guide.txt"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn r741_failed_audit_rolls_back_the_intent_and_isolates_only_the_unchanged_owner() {
        use crate::orchestration::worktree_mgr::tests::{
            mark_dispatch_settled, setup_settled_dispatch,
        };
        let service = OrchestrationService::open_in_memory("generation").unwrap();
        let (run, task, owner) = setup_settled_dispatch(&service, Path::new("repo"));
        service.commit(|s|{
            s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,owner_dispatch_id,repo_root,worktree_path,branch,base_commit,created_at)
                 VALUES('w',?1,?2,?3,'repo','checkout','taomni/fixture','oid',1)",params![run,task,owner]).unwrap();
            s.conn.execute_batch("CREATE TEMP TRIGGER stop_hold BEFORE INSERT ON audit_log
                WHEN NEW.policy='worktree.staging.hold.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
            Ok(())
        }).unwrap();
        mark_dispatch_settled(&service, &owner);
        let row = service.commit(|s| checkout(s, "w")).unwrap();
        assert!(
            service
                .commit(|s| {
                    let raw = reserve(s, "w", &row, "fp")?;
                    mark(s, "w", &row, &raw, "overlap")
                })
                .is_err()
        );
        service
            .commit(|s| {
                assert!(checkout(s, "w").is_ok());
                s.conn
                    .execute("UPDATE worktrees SET branch='taomni/reassigned'", [])
                    .unwrap();
                Ok(())
            })
            .unwrap();
        isolate(&service, "w", &row);
        let next = service.commit(|s| checkout(s, "w")).unwrap();
        assert_eq!(next.branch, "taomni/reassigned");
        isolate(&service, "w", &next);
        let s = service.store_guard().unwrap();
        assert!(checkout(&s, "w").is_err());
        let n: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key='worktree.cleanup.v1.w'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
    }
}
