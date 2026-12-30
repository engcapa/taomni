//! Local synthetic byte vectors and SQLite. The isolated real Git
//! scenarios live in a separate ignored hosted module.
use super::*;
use crate::orchestration::{
    artifact_retirement::staging as ledger, git_branch_read::retained::IndexWitness,
};
use sha1::Sha1;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

const STAGE_KEY: &str = "artifact.retire.v1.index.wt-d-1";

fn index_bytes(payload: &[u8], executable: bool) -> Vec<u8> {
    let mode: u32 = if executable { 0o100755 } else { 0o100644 };
    let mut content = Sha1::new();
    content.update(format!("blob {}\0", payload.len()));
    content.update(payload);
    let mut index = b"DIRC\0\0\0\x02\0\0\0\x01".to_vec();
    index.extend_from_slice(&[0; 24]);
    index.extend_from_slice(&mode.to_be_bytes());
    index.extend_from_slice(&[0; 12]);
    index.extend_from_slice(&content.finalize());
    index.extend_from_slice(b"\0\x09guide.txt\0");
    let checksum = Sha1::digest(&index);
    index.extend_from_slice(&checksum);
    index
}

fn private_root(base: &Path, common: &Path) {
    for dir in [
        common.to_owned(),
        common.join("worktrees"),
        common.join("worktrees/d-1"),
    ] {
        assert!(dir.starts_with(base));
        assert!(dir.symlink_metadata().unwrap().is_dir());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn path(f: &Fixture) -> PathBuf {
    f.origin.repo.common.join("worktrees/d-1/index")
}

fn put(f: &Fixture, body: &[u8]) {
    let file = path(f);
    assert!(file.starts_with(f._temp.path().canonicalize().unwrap()));
    let mut sink = fs::OpenOptions::new()
        .mode(0o600)
        .create_new(true)
        .write(true)
        .open(file)
        .unwrap();
    sink.write_all(body).unwrap();
}

fn sample(payload: &[u8]) -> Fixture {
    let f = original();
    private_root(
        &f._temp.path().canonicalize().unwrap(),
        &f.origin.repo.common,
    );
    put(&f, &index_bytes(payload, false));
    f
}

fn witness(f: &Fixture) -> IndexWitness {
    IndexWitness::capture(&f.origin.repo.root, &f.origin.checkout, BRANCH, &mut || {
        true
    })
    .unwrap()
}

fn remember_index(f: &Fixture) {
    let original = witness(f);
    f.owner
        .commit(|s| ledger::publish(s, &Entry::retained(s, ID)?, &original))
        .unwrap();
}

fn held(f: &mut Fixture) {
    let mut value = f.state();
    value["stageHold"] = json!("overlap");
    f.raw = value.to_string();
    f.owner.commit(|s|{
        Origin::forget(s,ID)?;
        s.conn.execute("UPDATE settings SET value_json=?1 WHERE key=?2",params![f.raw,MARKER]).unwrap();
        s.conn.execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            SELECT json_extract(value_json,'$.id'),'core:worktree','worktree.staging.hold.v1','quarantined','overlap',updated_at
            FROM settings WHERE key=?1",[MARKER]).unwrap();
        f.origin.record(s,ID,&f.raw,false)
    }).unwrap();
}

fn stage(f: &Fixture, cmd: Value) -> Result<Value> {
    f.call("main", json!({"type":"retainedIndex","action":cmd}))
}

fn start(f: &Fixture) -> Value {
    stage(f, json!({"type":"inspect","worktreeId":ID})).unwrap()
}

fn evaluate(f: &Fixture) -> Value {
    let source = start(f);
    assert_eq!(source["status"], "inspection", "{source}");
    assert_eq!(source.as_object().unwrap().len(), 21);
    assert_eq!(source["indexScope"]["limitBytes"], 131072);
    let result = stage(f, confirm("compare", &source)).unwrap();
    assert_eq!(result["status"], "indexReport", "{result}");
    assert_eq!(result["inspection"], source["review"]);
    assert_eq!(result["indexScope"], source["indexScope"]);
    assert_eq!(result["checkpointAtMs"], source["checkpointAtMs"]);
    assert_eq!(result["gitStatusChecked"], false);
    assert_eq!(result["quarantined"], true);
    assert_eq!(result.as_object().unwrap().len(), 18);
    assert!(result["review"].is_null());
    assert!(stage(f, confirm("compare", &source)).is_err());
    for marker in [
        TREE,
        REFERENCE,
        "guide.txt",
        "private reason",
        "sensitive staged contents",
    ] {
        assert!(!result.to_string().contains(marker));
    }
    result
}

#[test]
fn r741_legacy_publication_compares_current_index_and_files_without_backfilling_an_origin() {
    let f = sample(b"sensitive staged contents");
    let raw = f.state();
    let index = fs::read(path(&f)).unwrap();
    let result = evaluate(&f);
    assert_eq!(result["indexScope"]["recorded"], false);
    assert_eq!(result["staging"]["original"], "unavailable");
    assert_eq!(result["staging"]["diskMatchesPublished"], true);
    assert_eq!(result["staging"]["stagingMatchesPublished"], false);
    assert_eq!(result["staging"]["counts"]["contentOnly"], 1);
    assert!(saved(&f).is_none());
    assert!(
        read(&f.owner.store_guard().unwrap(), STAGE_KEY)
            .unwrap()
            .is_none()
    );
    assert_eq!(f.state(), raw);
    assert_eq!(fs::read(path(&f)).unwrap(), index);
    assert_eq!(
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
        b"original"
    );
    active(&f);
}

#[test]
fn r741_detects_original_index_identity_change_distinct_from_semantic_or_onsite_changes() {
    let f = sample(b"original");
    remember_index(&f);
    let result = evaluate(&f);
    assert_eq!(result["indexScope"]["recorded"], true);
    assert_eq!(result["staging"]["original"], "exact");
    assert_eq!(result["staging"]["diskMatchesPublished"], true);
    assert_eq!(result["staging"]["stagingMatchesPublished"], true);
    assert_eq!(result["staging"]["counts"]["unchanged"], 1);
    fs::rename(path(&f), f._temp.path().join("previous-index")).unwrap();
    put(&f, &index_bytes(b"original", false));
    assert_eq!(evaluate(&f)["staging"]["original"], "metadata");
    fs::write(path(&f), index_bytes(b"original", true)).unwrap();
    let changed = evaluate(&f);
    assert_eq!(changed["staging"]["original"], "changed");
    assert_eq!(changed["staging"]["counts"]["modeOnly"], 1);
    fs::write(f.origin.checkout.join("guide.txt"), b"current!").unwrap();
    let result = evaluate(&f);
    assert_eq!(result["staging"]["diskMatchesPublished"], false);
    assert_eq!(result["staging"]["counts"]["contentAndMode"], 1);
    active(&f);
}

#[test]
fn r741_mixed_change_hold_blocks_ordinary_cleanup_and_keeps_only_the_dedicated_read_path() {
    let mut f = sample(b"staged");
    remember_index(&f);
    held(&mut f);
    let raw = f.state();
    assert_eq!(start(&f)["indexScope"]["hold"], "overlap");
    assert_eq!(view(&f)["status"], "protected");
    assert_eq!(inspect(&f)["status"], "protected");
    assert!(f.item().is_err());
    assert_eq!(
        f.call("main", json!({"type":"list"})).unwrap()["items"][0]["state"],
        "protected"
    );
    assert_eq!(evaluate(&f)["staging"]["original"], "exact");
    assert!(saved(&f).is_none());
    assert_eq!(f.state(), raw);
    f.set("UPDATE audit_log SET result='other' WHERE policy='worktree.staging.hold.v1'");
    assert_eq!(start(&f)["status"], "protected");
    active(&f);
}

#[test]
fn r741_only_the_same_desktop_review_can_compare_or_dismiss_and_no_mode_permits_keep() {
    let f = sample(b"original");
    let source = start(&f);
    let cancel = json!({"type":"dismiss","review":source["review"]});
    assert!(request(&f, cancel.clone()).is_err());
    assert!(call(&f, cancel.clone()).is_err());
    assert!(
        f.call("other", json!({"type":"retainedIndex","action":cancel}))
            .is_err()
    );
    assert!(stage(&f, confirm("keep", &source)).is_err());
    assert!(request(&f, confirm("compare", &source)).is_err());
    assert_eq!(stage(&f, cancel.clone()).unwrap()["status"], "dismissed");
    assert!(stage(&f, cancel).is_err());
    assert!(stage(&f, confirm("compare", &source)).is_err());
    let source = view(&f);
    assert!(stage(&f, confirm("compare", &source)).is_err());
    let pending = request(&f, confirm("compare", &source)).unwrap();
    assert_eq!(pending["status"], "matched");
    assert!(stage(&f, confirm("keep", &pending)).is_err());
    assert_eq!(
        request(&f, confirm("keep", &pending)).unwrap()["status"],
        "kept"
    );
    let previous = saved(&f).unwrap();
    let result = evaluate(&f);
    assert!(result["previousAtMs"].is_number());
    assert_eq!(saved(&f).unwrap(), previous);
    active(&f);
}

#[test]
fn r741_absent_half_duplicate_or_changed_witness_never_becomes_legacy_or_grants_recovery() {
    for sql in [
        "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.index.%'",
        "DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'",
        "UPDATE audit_log SET result='other' WHERE policy='worktree.preserved.index.v1'",
        "UPDATE settings SET updated_at=8 WHERE key LIKE 'artifact.retire.v1.index.%'",
        "UPDATE settings SET value_json=json_set(value_json,'$.proof.image','changed') WHERE key LIKE 'artifact.retire.v1.index.%'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='worktree.preserved.index.v1'",
    ]{
        let f=sample(b"original");
        remember_index(&f);
        f.set(sql);
        assert_eq!(start(&f)["status"],"protected");
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r741_changed_index_busy_file_hidden_conflict_or_replaced_source_blocks_publication() {
    for cause in [
        "changed", "locked", "corrupt", "symlink", "hardlink", "missing", "merge", "mode",
        "branch", "source",
    ] {
        let f = sample(b"original");
        let file = path(&f);
        let view = start(&f);
        let admin = file.parent().unwrap();
        match cause {
            "changed" => fs::write(&file, index_bytes(b"modified", false)).unwrap(),
            "locked" => fs::write(admin.join("index.lock"), []).unwrap(),
            "corrupt" => fs::write(&file, b"DIRC").unwrap(),
            "symlink" => {
                fs::rename(&file, admin.join("else")).unwrap();
                symlink("else", &file).unwrap();
            }
            "hardlink" => fs::hard_link(&file, admin.join("else")).unwrap(),
            "missing" => fs::remove_file(&file).unwrap(),
            "merge" => fs::write(admin.join("MERGE_HEAD"), b"conflict").unwrap(),
            "mode" => fs::write(&file, index_bytes(b"original", true)).unwrap(),
            "branch" => fs::write(admin.join("HEAD"), "ref: refs/heads/main\n").unwrap(),
            _ => f.set("UPDATE tasks SET revision=revision+1"),
        }
        if let Ok(reply) = stage(&f, confirm("compare", &view)) {
            assert_eq!(reply["status"], "protected", "{cause}");
            assert!(reply.get("staging").is_none());
        }
        assert!(stage(&f, confirm("compare", &view)).is_err());
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r741_owner_lock_and_relaunch_expire_approvals_without_losing_the_original_witness() {
    let mut f = sample(b"original");
    remember_index(&f);
    let source = start(&f);
    let raw = f.state();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(stage(&f, confirm("compare", &source)).is_err());
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    assert!(stage(&f, confirm("compare", &source)).is_err());
    assert_eq!(evaluate(&f)["staging"]["original"], "exact");
    assert_eq!(f.state(), raw);
    active(&f);
}

#[test]
fn r741_snapshot_drops_the_private_index_witness_and_cannot_transfer_a_pending_comparison() {
    let f = sample(b"sensitive staged contents");
    remember_index(&f);
    let source = start(&f);
    let copy = f._temp.path().join("copy.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let db = rusqlite::Connection::open(copy).unwrap();
    let (count, detached): (i64, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key LIKE 'artifact.retire.v1.%'),
            json_extract(value_json,'$.detached') FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((count, detached), (0, true));
    let raw: String = db
        .query_row("SELECT group_concat(result) FROM audit_log", [], |r| {
            r.get(0)
        })
        .unwrap();
    for marker in [
        "sensitive staged contents",
        "guide.txt",
        source["review"].as_str().unwrap(),
    ] {
        assert!(!raw.contains(marker));
    }
    assert_eq!(evaluate(&f)["staging"]["original"], "exact");
    active(&f);
}

#[test]
fn r741_disposal_of_index_metadata_requires_the_exact_existing_pair_and_preserves_damaged_rows() {
    for corrupt in [false, true] {
        let f = sample(b"original");
        remember_index(&f);
        if corrupt {
            f.set(
                "UPDATE audit_log SET result='mismatch' WHERE policy='worktree.preserved.index.v1'",
            );
        }
        let before = read(&f.owner.store_guard().unwrap(), STAGE_KEY).unwrap();
        assert!(before.is_some());
        f.owner
            .commit(|s| ledger::forget(s, &Entry::retained(s, ID)?))
            .unwrap();
        assert_eq!(
            read(&f.owner.store_guard().unwrap(), STAGE_KEY).unwrap(),
            before
        );
        active(&f);
        // Model the separate retirement path only in a disposable ledger.
        f.set("UPDATE worktrees SET quarantined=0;
            UPDATE settings SET value_json=json_set(value_json,'$.state','removed') WHERE key='worktree.cleanup.v1.wt-d-1'");
        f.owner
            .commit(|s| ledger::forget(s, &Entry::read(s, ID)?))
            .unwrap();
        let after = read(&f.owner.store_guard().unwrap(), STAGE_KEY).unwrap();
        if corrupt {
            assert_eq!(before, after);
        } else {
            assert!(after.is_none());
        }
        assert_eq!(fs::read(path(&f)).unwrap(), index_bytes(b"original", false));
    }
}

#[cfg(target_os = "linux")]
#[path = "retained_index_hosted.rs"]
mod hosted;

#[path = "extended_index_tests.rs"]
mod extended;

#[path = "recovery_tests.rs"]
mod recovery;

#[path = "retained_conflict_tests.rs"]
mod conflicts;
