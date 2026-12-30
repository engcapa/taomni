//! Production selection, file contents, leases, SQLite queue and audit.
//! The real managed process and final stream are separate hosted checks.
use super::*;
use crate::orchestration::{
    acp_document::{
        Original,
        turn::{self, Permit},
    },
    contract::AuthenticatedPrincipal,
};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const WIN_SNAPSHOT: &str = "windows-lpac-workspace-v1";
const MAC_SNAPSHOT: &str = "macos-wasi-workspace-v1";
const FILE: &str = "selected-text.md";
const BODY: &str = "A new public note\r\n第二行 <b>example</b>";

fn pinned(mode: &str, files: usize) -> (Ready, PathBuf) {
    let mut r = Ready::new(mode);
    let root = r.f._dir.path().canonicalize().unwrap().join("project");
    fs::create_dir(&root).unwrap();
    let path = root.join(FILE);
    fs::write(&path, BODY).unwrap();
    let claim = &r.f.claim;
    r.f.owner.commit(|s|{
        let commit="a".repeat(40);
        let root=root.to_str().unwrap();
        s.conn.execute("UPDATE runs SET project_id=?1,pinned_repo_root=?1,pinned_base_commit=?2 WHERE id=?3",
            rusqlite::params![root,commit,claim.run_id]).unwrap();
        s.conn.execute("UPDATE tasks SET spec_json=json_set(spec_json,
            '$.projectId',?1,'$.objective','classify text','$.baseRef','main',
            '$.pinnedBaseCommit',?2) WHERE id=?3",
            rusqlite::params![root,commit,claim.task_id]).unwrap();
        let at:i64=s.conn.query_row("SELECT json_extract(spec_json,'$.approvedAtMs') FROM tasks WHERE id=?1",
            [&claim.task_id],|row|row.get(0)).unwrap();
        assert_eq!(s.conn.execute("DELETE FROM settings WHERE key='acp.text.plan.v1.'||?1",[&claim.task_id]).unwrap(),1);
        r.f.pin.record_text_approval(s,&AuthenticatedPrincipal::desktop_human("main",at),
             &claim.run_id,Some(&["worktree:read".into()]),Some(&json!(r.f.pin.binding())),at)?;
        Ok(())
    }).unwrap();
    if files > 0 {
        r.original = Some(Arc::new(
            Original::fixture(&r.f.owner, claim, &r.f.pin, files).unwrap(),
        ));
    }
    (r, path)
}

fn turn<'a>(history: &'a History) -> Complete<'a> {
    Complete {
        prior: Some(history),
        prompt: 4,
        message: "native-2",
        ids: vec!["second"],
        nonce: "second-nonce",
        parts: vec!["Second answer"],
        expires: i64::MAX,
    }
}

fn permit(r: &Ready, v: &Value, answer: Complete<'_>) -> Result<Permit> {
    let req: Request =
        serde_json::from_value(r.request(json!({"type":"pickTurnFile","review":v["review"]})))
            .unwrap();
    r.source()
        .turn_permit(&*r.f.owner.store_guard()?, &r.f.owner, "main", &req, answer)
}

fn preview(r: &Ready, p: &Path, v: &Value, answer: Complete<'_>) -> Result<Value> {
    let permit = permit(r, v, answer)?;
    let selected = permit.capture(&r.f.owner, p)?;
    selected.publish(&r.f.owner, &permit, &r.revision)
}

fn command(v: &Value, added: &Value, digest: Option<&Value>) -> Value {
    let mut approval =
        json!({"kind":if digest.is_some(){"add"}else{"reuse"},"added":added,"confirmed":true});
    if let Some(d) = digest {
        approval["digest"] = d.clone();
    }
    let original = &v["conversation"]["original"];
    let mut cmd = json!({"type":"followTurnFile","text":PROMPT,"review":v["review"],
        "confirmed":true,"useOriginal":!original.is_null(),"approval":approval});
    if !original.is_null() {
        cmd["original"] = original.clone();
    }
    cmd
}

fn add(v: &Value, p: &Value) -> Value {
    command(v, &p["added"], Some(&p["digest"]))
}

fn renew(r: &Ready) {
    let o = &r.f.owner;
    let c = &r.f.claim;
    o.leases.revoke_all();
    o.leases
        .issue(
            format!("worker:{}", c.task_id),
            PrincipalRole::Worker,
            o.generation(),
            o.instance_id(),
            Some(c.run_id.clone()),
            Some(c.dispatch_id.clone()),
            c.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
}

#[tokio::test]
async fn r721_one_fresh_file_reaches_only_the_rotated_original_worker_and_later_turns_require_explicit_reuse()
 {
    for (mode, count) in [(WIN, 0), (MAC, 1), (WIN_SNAPSHOT, 2), (MAC_SNAPSHOT, 8)] {
        let (mut r, path) = pinned(mode, count);
        let old = r.preview().unwrap();
        let p = preview(&r, &path, &old, answer()).unwrap();
        assert_eq!(p["text"], BODY);
        assert_eq!(p["added"]["turn"], 2);
        assert_eq!(p["added"]["bytes"], BODY.len());
        assert_eq!(p["relative"], FILE);
        assert_eq!(p["status"], "turnFileReady");
        assert_eq!(p["review"], old["review"]);
        assert_ne!(p["added"]["release"], p["digest"]);
        assert!(!p.to_string().contains(r.f._dir.path().to_str().unwrap()));
        let (receipt, pending) = queue(&r, "main", add(&old, &p), answer()).unwrap();
        assert_eq!(receipt["added"], p["added"]);
        assert_eq!(receipt["original"], old["conversation"]["original"]);
        assert!(receipt["expiresAtMs"].as_i64().unwrap() <= p["expiresAtMs"].as_i64().unwrap());
        assert!(queue(&r, "main", add(&old, &p), answer()).is_err());
        let mut sent = take(&mut r, pending, "private-nonce");
        let doc = sent.file.take().unwrap();
        let witness = doc.receipt.clone();
        assert!(!witness.current(&r.process, 2));
        assert!(sent.history.delivery_context(&r.process, 2, Some(&witness)));
        renew(&r);
        {
            let s = r.f.owner.store_guard().unwrap();
            let (body, frame) = doc
                .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&body).unwrap(),
                json!({"untrustedPublicText":BODY})
            );
            assert!(frame.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
            let visible: String = s
                .conn
                .query_row(
                    "SELECT group_concat(data) FROM (
                SELECT result AS data FROM audit_log UNION ALL SELECT projection_json FROM events
                UNION ALL SELECT value_json FROM settings)",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            for word in [
                FILE,
                "A new public note",
                PROMPT,
                p["digest"].as_str().unwrap(),
                p["added"]["release"].as_str().unwrap(),
                old["review"].as_str().unwrap(),
            ] {
                assert!(!visible.contains(word));
                if word != p["added"]["release"].as_str().unwrap()
                    && word != old["review"].as_str().unwrap()
                {
                    assert!(!receipt.to_string().contains(word));
                }
            }
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        witness.flushed();
        fs::remove_file(path).unwrap();
        let later = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(later["conversation"]["added"], p["added"]);
        assert_eq!(later["conversation"]["original"], receipt["original"]);
        assert!(permit(&r, &later, turn(&sent.history)).is_err());
        assert!(queue(&r, "main", action(&later), turn(&sent.history)).is_err());
        assert!(queue(&r, "main", add(&later, &p), turn(&sent.history)).is_err());
        if count != 0 {
            let mut old_cmd = action(&later);
            old_cmd["type"] = json!("followContext");
            old_cmd["useOriginal"] = json!(true);
            old_cmd["original"] = receipt["original"].clone();
            assert!(queue(&r, "main", old_cmd, turn(&sent.history)).is_err());
        }
        let reuse = command(&later, &p["added"], None);
        let mut forged = reuse.clone();
        forged["approval"]["added"]["release"] = json!("1".repeat(64));
        assert!(queue(&r, "main", forged, turn(&sent.history)).is_err());
        let (receipt, pending) = queue(&r, "main", reuse, turn(&sent.history)).unwrap();
        assert_eq!(receipt["added"], p["added"]);
        assert_eq!(receipt["turn"], 3);
        let third = take(&mut r, pending, "second-nonce");
        assert!(third.file.is_none());
        assert!(third.history.delivery_context(&r.process, 3, None));
        assert!(
            !third
                .history
                .delivery_context(&Arc::new(AtomicBool::new(false)), 3, None)
        );
    }
}

#[tokio::test]
async fn r721_first_addition_can_follow_an_ordinary_question_and_requires_all_earlier_evidence() {
    let (mut r, path) = pinned(MAC, 0);
    let next = queued(&r);
    let sent = take(&mut r, next, "private-nonce");
    record(&mut r, 4);
    renew(&r);
    let old = review(&r, turn(&sent.history)).unwrap();
    let p = preview(&r, &path, &old, turn(&sent.history)).unwrap();
    assert_eq!(p["added"]["turn"], 3);
    let cmd = add(&old, &p);
    sql(
        &r,
        "SAVEPOINT previous; UPDATE audit_log SET result='{}' WHERE policy='acp.text.follow.v1'",
    );
    assert!(permit(&r, &old, turn(&sent.history)).is_err());
    sql(&r, "ROLLBACK TO previous; RELEASE previous");
    assert!(queue(&r, "main", cmd, turn(&sent.history)).is_ok());
}

#[tokio::test]
async fn r721_attachment_refuses_stale_inputs_foreign_epochs_process_replacement_and_ambiguous_leases()
 {
    for issue in 0..12 {
        let (mut r, path) = pinned(WIN, 0);
        let old = r.preview().unwrap();
        let p = preview(&r, &path, &old, answer()).unwrap();
        let original = permit(&r, &old, answer()).unwrap();
        match issue {
            0 => fs::write(&path, "Changed").unwrap(),
            1 => {
                fs::rename(&path, path.with_extension("old")).unwrap();
                fs::write(&path, BODY).unwrap();
            }
            2 => {
                r.process.store(true, Ordering::Release);
            }
            3 => {
                r.process = Arc::new(AtomicBool::new(false));
            }
            4 => {
                r.f.owner.acp_documents.revoke();
            }
            5 => {
                renew(&r);
            }
            6 => sql(&r, "UPDATE runs SET pinned_base_commit='different'"),
            7 => {
                r.f.owner.on_vault_locked(now_ms()).unwrap();
            }
            8 => {
                original
                    .discard(&r.f.owner, p["added"]["release"].as_str().unwrap())
                    .unwrap();
            }
            9 => {
                let other = preview(&r, &path, &old, answer()).unwrap();
                assert_ne!(other["added"], p["added"]);
                assert!(
                    original
                        .discard(&r.f.owner, p["added"]["release"].as_str().unwrap())
                        .is_err()
                );
            }
            10 => {
                r.f.owner
                    .leases
                    .issue(
                        format!("worker:{}", r.f.claim.task_id),
                        PrincipalRole::Worker,
                        r.f.owner.generation(),
                        r.f.owner.instance_id(),
                        Some(r.f.claim.run_id.clone()),
                        Some(r.f.claim.dispatch_id.clone()),
                        1,
                        "cli",
                        now_ms(),
                    )
                    .unwrap();
            }
            _ => sql(&r, "UPDATE dispatches SET fenced_at=1"),
        }
        assert!(
            queue(&r, "main", add(&old, &p), answer()).is_err(),
            "{issue}"
        );
        assert_eq!(counts(&r).1, 0);
    }
}

#[tokio::test]
async fn r721_picker_is_owner_only_and_refuses_paths_contents_and_expired_answer_in_the_request() {
    let (r, file) = pinned(WIN, 0);
    let v = r.preview().unwrap();
    let base = json!({"type":"pickTurnFile","review":v["review"]});
    let req: Request = serde_json::from_value(r.request(base.clone())).unwrap();
    for key in [
        "path",
        "relative",
        "content",
        "root",
        "digest",
        "added",
        "approval",
        "confirmed",
    ] {
        let mut bad = base.clone();
        bad[key] = json!("anything");
        assert!(serde_json::from_value::<Request>(r.request(bad)).is_err());
    }
    {
        let db = r.f.owner.store_guard().unwrap();
        assert!(
            r.source()
                .turn_permit(&db, &r.f.owner, "popup", &req, answer())
                .is_err()
        );
        let expired = Complete {
            expires: now_ms() - 1,
            ..answer()
        };
        assert!(
            r.source()
                .turn_permit(&db, &r.f.owner, "main", &req, expired)
                .is_err()
        );
    }
    let p = permit(&r, &v, answer()).unwrap();
    let other = turn::exclusive(&r.f.owner, || turn::exclusive(&r.f.owner, || Ok(())));
    assert!(other.is_err());
    assert!(turn::exclusive(&r.f.owner, || Ok(())).is_ok());
    let outside = r.f._dir.path().join("public.txt");
    fs::write(&outside, BODY).unwrap();
    assert!(p.capture(&r.f.owner, &outside).is_err());
    for (name, body) in [
        ("body.txt", "".to_owned()),
        (".hidden.txt", BODY.to_owned()),
        ("input.rs", BODY.to_owned()),
        ("public.txt", "密".repeat(1366)),
        ("document.md", "password=sample".to_owned()),
        ("invisible.md", "suggestion\u{2061}command".to_owned()),
        ("text.md", "line\rreturn".to_owned()),
        ("example.txt", "A\0B".to_owned()),
        ("file.md", "Bearer Abc123456".to_owned()),
    ] {
        let path = file.with_file_name(name);
        fs::write(&path, body).unwrap();
        assert!(p.capture(&r.f.owner, &path).is_err(), "{name}");
    }
    for content in [
        file.to_string_lossy().into_owned(),
        r.f.owner.data_dir().unwrap().to_string_lossy().into_owned(),
        format!("lease-{}", "1".repeat(32)),
    ] {
        fs::write(&file, content).unwrap();
        assert!(p.capture(&r.f.owner, &file).is_err());
    }
    fs::write(&file, "a".repeat(4096)).unwrap();
    let draft = p.capture(&r.f.owner, &file).unwrap();
    fs::write(&file, "b".repeat(4096)).unwrap();
    assert!(draft.publish(&r.f.owner, &p, &r.revision).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r721_no_downgrade_or_cross_target_transfer_without_each_original_and_new_approval() {
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let p = preview(&r, &path, &v, answer()).unwrap();
    let action = add(&v, &p);
    for changed in 0..11 {
        let mut bad = action.clone();
        match changed {
            0 => bad["confirmed"] = json!(false),
            1 => bad["useOriginal"] = json!(false),
            2 => bad["original"]["release"] = json!("0".repeat(64)),
            3 => bad["approval"]["confirmed"] = json!(false),
            4 => bad["approval"]["added"]["turn"] = json!(3),
            5 => bad["approval"]["added"]["release"] = json!("c".repeat(64)),
            6 => bad["approval"]["added"]["bytes"] = json!(1),
            7 => bad["approval"]["digest"] = json!("0".repeat(64)),
            8 => bad["text"] = json!("secret=not-public"),
            9 => bad["review"] = json!("0".repeat(64)),
            _ => {
                bad.as_object_mut().unwrap().remove("original");
            }
        }
        assert!(queue(&r, "main", bad, answer()).is_err(), "{changed}");
    }
    for field in ["relative", "path", "source", "review", "text", "body"] {
        let mut bad = action.clone();
        bad["approval"][field] = json!("injected");
        assert!(serde_json::from_value::<Request>(r.request(bad)).is_err());
    }
    assert!(queue(&r, "detached", action.clone(), answer()).is_err());
    let (other, _) = pinned(MAC_SNAPSHOT, 2);
    let other_answer = other.preview().unwrap();
    assert!(queue(&other, "main", add(&other_answer, &p), answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
    assert_eq!(counts(&other), (0, 0));
    assert!(queue(&r, "main", action, answer()).is_ok());
}

#[tokio::test]
async fn r721_selection_is_consumed_once_when_rollback_or_disclosure_loses_its_receipt() {
    let (r, path) = pinned(WIN, 0);
    let v = r.preview().unwrap();
    let p = preview(&r, &path, &v, answer()).unwrap();
    let cmd = add(&v, &p);
    sql(
        &r,
        "CREATE TEMP TRIGGER stop_after_approval BEFORE INSERT ON resume_queue
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    );
    assert!(queue(&r, "main", cmd.clone(), answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
    sql(&r, "DROP TRIGGER stop_after_approval");
    assert!(queue(&r, "main", cmd, answer()).is_err());
    let current = preview(&r, &path, &v, answer()).unwrap();
    let cmd = add(&v, &current);
    let (_, pending) = queue(&r, "main", cmd.clone(), answer()).unwrap();
    drop(pending);
    assert!(queue(&r, "main", cmd, answer()).is_err());
    assert_eq!(counts(&r), (1, 1));
}

#[tokio::test]
async fn r721_final_frame_check_refuses_late_replacement_new_lease_cancellation_and_vault_changes()
{
    for issue in 0..7 {
        let (mut r, path) = pinned(MAC, 0);
        let v = r.preview().unwrap();
        let p = preview(&r, &path, &v, answer()).unwrap();
        let (_, queued) = queue(&r, "main", add(&v, &p), answer()).unwrap();
        let mut sent = take(&mut r, queued, "private-nonce");
        let doc = sent.file.take().unwrap();
        let witness = doc.receipt.clone();
        let owner = &r.f.owner;
        if issue != 0 {
            renew(&r);
        }
        let prepared = {
            let store = owner.store_guard().unwrap();
            doc.release(owner, &store, &r.f.claim, &r.f.pin, &r.process)
        };
        if issue == 0 {
            assert!(prepared.is_err());
            continue;
        }
        let (_, frame) = prepared.unwrap();
        let check = || {
            let db = owner.store_guard().unwrap();
            frame.check(owner, &db, &r.f.claim, &r.f.pin, &r.process)
        };
        assert!(check());
        match issue {
            1 => fs::write(path, "replacement").unwrap(),
            2 => {
                fs::rename(&path, path.with_extension("moved")).unwrap();
                fs::write(path, BODY).unwrap();
            }
            3 => renew(&r),
            4 => r.process.store(true, Ordering::Release),
            5 => owner.acp_documents.revoke(),
            _ => {
                owner.on_vault_locked(now_ms()).unwrap();
            }
        }
        assert!(!check(), "{issue}");
        assert!(!witness.current(&r.process, 2));
    }
}

#[path = "acp_output_series_tests.rs"]
mod series;
