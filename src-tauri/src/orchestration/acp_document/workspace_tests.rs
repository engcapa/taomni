//! File selection and release use disposable local inputs. Windows kernel
//! isolation and the actual picker require separate hosted runs.
use super::*;
use std::sync::atomic::AtomicBool;

#[path = "linux_workspace_tests.rs"]
mod linux;

const MODE: &str = "windows-lpac-workspace-v1";
const OTHER: &str = "source.rs";
const CODE: &str = "fn greet() {}\n";

fn setup() -> Test {
    let t = Test::mode(MODE);
    fs::write(t.root.join(OTHER), CODE).unwrap();
    t
}

fn pick(t: &Test, paths: Vec<PathBuf>) -> Result<Value> {
    preview_files(&t.owner, "main", t.req(), t.pin.clone(), |root| {
        assert_eq!(root, t.root);
        Ok(Some(paths))
    })
}

fn select(t: &Test) -> Value {
    pick(t, vec![t.root.join(NAME), t.root.join(OTHER)]).unwrap()
}

fn confirm(v: &Value) -> Value {
    let checks: Vec<_> = v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            json!({
                "ordinal":entry["ordinal"],"digest":entry["digest"],"confirmed":true
            })
        })
        .collect();
    json!({"confirmed":true,"review":v["review"],"digest":v["digest"],"entries":checks})
}

fn active(t: &Test) -> ClaimedDispatch {
    t.activate_with(confirm(&select(t)))
}

#[test]
fn r421_only_the_exact_paired_windows_mode_accepts_a_workspace_approval() {
    let t = setup();
    assert!(t.pin.text_only() && t.pin.windows_workspace() && !t.pin.mac_text());
    assert_eq!(t.pin.preview()["isolation"], MODE);
    assert!(
        preview(&t.owner, "main", t.req(), t.pin.clone(), |_| panic!(
            "single picker"
        ))
        .is_err()
    );
    let files = select(&t);
    let decision = confirm(&files);
    let text = Test::new();
    assert_ne!(t.pin.binding(), text.pin.binding());
    assert!(text.authorize(&decision).is_err());
    assert!(!text.pin.windows_workspace());
    assert!(pick(&text, vec![text.root.join(NAME), text.root.join(NAME)]).is_err());
    assert!(t.authorize(&text.select()).is_err());
    let mac = Test::mode("macos-wasi-text-v1");
    assert!(!mac.pin.windows_workspace());
    assert_ne!(mac.pin.binding(), t.pin.binding());
    assert!(mac.authorize(&decision).is_err());
    let mut answer = json!({});
    receipt(&json!({"acpDocumentReview":decision}), &mut answer);
    assert_eq!(
        answer,
        json!({"acpDocumentReviewed":true,
        "acpWorkspaceReviewed":{"files":2,"reviewRef":reference(files["review"].as_str().unwrap())}})
    );
    assert!(
        !answer
            .to_string()
            .contains(files["review"].as_str().unwrap())
    );
}

#[test]
fn r421_native_multi_picker_rechecks_main_owner_original_plan_and_vault_after_close() {
    let t = setup();
    let fail = |_: &Path| -> Result<Option<Vec<PathBuf>>> { panic!("unexpected native picker") };
    assert!(preview_files(&t.owner, "detached", t.req(), t.pin.clone(), fail).is_err());
    let mut stale = t.req();
    stale.peer_ref = "a".repeat(64);
    assert!(preview_files(&t.owner, "main", stale, t.pin.clone(), fail).is_err());
    let cancelled = preview_files(&t.owner, "main", t.req(), t.pin.clone(), |_| {
        assert!(preview_files(&t.owner, "main", t.req(), t.pin.clone(), fail).is_err());
        Ok(None)
    })
    .unwrap();
    assert!(cancelled.is_null());
    assert!(
        preview_files(&t.owner, "main", t.req(), t.pin.clone(), |root| {
            t.owner.on_vault_locked(now_ms())?;
            t.owner.on_vault_unlocked();
            Ok(Some(vec![root.join(NAME), root.join(OTHER)]))
        })
        .is_err()
    );
    assert!(t.owner.acp_documents.pending.lock().unwrap().is_empty());
    assert!(
        preview_files(&t.owner, "main", t.req(), t.pin.clone(), |root| {
            t.owner
                .store_guard()?
                .conn
                .execute("UPDATE runs SET pinned_base_commit='changed'", [])
                .unwrap();
            Ok(Some(vec![root.join(NAME), root.join(OTHER)]))
        })
        .is_err()
    );
}

#[test]
fn r421_workspace_requires_a_distinct_bounded_set_of_safe_local_files() {
    let t = setup();
    let a = t.root.join(NAME);
    let b = t.root.join(OTHER);
    for invalid in [
        vec![],
        vec![a.clone()],
        vec![a.clone(), a.clone()],
        vec![b.clone(); 9],
        vec![a.clone(), t.root.clone()],
        vec![b.clone(), t.root.join("missing.md")],
    ] {
        assert!(pick(&t, invalid).is_err());
    }
    let outside = t.root.parent().unwrap().join("outside.md");
    fs::write(&outside, "public").unwrap();
    assert!(pick(&t, vec![a.clone(), outside]).is_err());
    for text in [
        " ",
        "x\u{0001}y",
        "Endpoint\u{2067}hidden",
        "public\npassword = TOPSECRET",
    ] {
        fs::write(&b, text).unwrap();
        assert!(pick(&t, vec![a.clone(), b.clone()]).is_err());
    }
    fs::write(&a, vec![b'x'; source::LIMIT]).unwrap();
    fs::write(&b, vec![b'y'; source::LIMIT]).unwrap();
    let max = select(&t);
    assert_eq!(max["bytes"], 32 * 1024);
    let c = t.root.join("one.md");
    fs::write(&c, "z").unwrap();
    assert!(pick(&t, vec![a.clone(), b.clone(), c]).is_err());
    let alias = t.root.join("alias.txt");
    fs::hard_link(&b, &alias).unwrap();
    assert!(pick(&t, vec![a, alias]).is_err());
    assert!(t.authorize(&confirm(&max)).is_err());
}

#[test]
fn r421_rejects_partial_reordered_spliced_ambiguous_or_unconfirmed_rows() {
    let t = setup();
    let view = select(&t);
    assert_eq!(view["entries"][0]["text"], PUBLIC);
    assert_eq!(view["entries"][1]["text"], CODE);
    assert_eq!(view["bytes"], PUBLIC.len() + CODE.len());
    let ok = confirm(&view);
    for variant in [
        "inline",
        "extra",
        "reorder",
        "no",
        "changed",
        "duplicated",
        "missing",
        "ticket",
        "ordinal",
        "null",
    ] {
        let mut bad = ok.clone();
        match variant {
            "inline" => {
                bad.as_object_mut().unwrap().remove("entries");
            }
            "extra" => bad["entries"][0]["relative"] = json!(NAME),
            "reorder" => bad["entries"].as_array_mut().unwrap().reverse(),
            "no" => bad["entries"][0]["confirmed"] = json!(false),
            "changed" => bad["entries"][1]["digest"] = json!("0".repeat(64)),
            "duplicated" => bad["entries"][1] = ok["entries"][0].clone(),
            "missing" => {
                bad["entries"].as_array_mut().unwrap().pop();
            }
            "ticket" => bad["review"] = json!(Uuid::new_v4().to_string()),
            "ordinal" => bad["entries"][0]["ordinal"] = json!(0),
            "null" => bad["entries"] = Value::Null,
            _ => unreachable!(),
        }
        assert!(t.authorize(&bad).is_err(), "{variant}");
        assert!(
            bound(&t.owner.store_guard().unwrap(), &t.task)
                .unwrap()
                .is_none()
        );
    }
    let reverse = pick(&t, vec![t.root.join(OTHER), t.root.join(NAME)]).unwrap();
    assert_ne!(reverse["digest"], view["digest"]);
    assert!(t.authorize(&ok).is_err());
    let mut dropped = t.req();
    dropped.dismiss = Some(reverse["review"].as_str().unwrap().into());
    assert_eq!(
        preview_files(&t.owner, "main", dropped, t.pin.clone(), |_| panic!(
            "dismissal"
        ))
        .unwrap()["dismissed"],
        true
    );
    assert!(t.authorize(&confirm(&reverse)).is_err());
}

#[test]
fn r421_first_admission_is_single_use_without_source_names_paths_or_content_in_the_prompt() {
    let t = setup();
    let claim = active(&t);
    before_start(
        &t.owner,
        t.owner.vault_epoch(),
        &t.pin,
        &t.run,
        &t.task,
        &claim.dispatch_id,
    )
    .unwrap();
    let (frame, block) = t.build(&claim).unwrap();
    let (second, _) = t.build(&claim).unwrap();
    let (ordinary, _) = t.build(&claim).unwrap();
    assert!(ordinary.consume(&t.owner).is_err());
    let bytes = frame.snapshot.as_ref().unwrap();
    let snapshot: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(
        snapshot,
        json!({"version":1,"entries":[{"ordinal":1,"text":PUBLIC},{"ordinal":2,"text":CODE}]})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&block).unwrap(),
        json!({"untrustedReadOnlyWorkspace":{
            "version":1,"file":"reviewed-workspace.json","count":2,"sha256":hex::encode(Sha256::digest(bytes.as_slice()))
        }})
    );
    for raw in [NAME, OTHER, "public excerpt", "fn greet", "project"] {
        assert!(!block.contains(raw));
    }
    let mut granted = 0;
    let live = AtomicBool::new(true);
    frame
        .commit(
            &t.owner,
            &live,
            Some(&mut || {
                granted += 1;
                true
            }),
        )
        .unwrap();
    assert_eq!(granted, 1);
    assert!(
        second
            .commit(&t.owner, &live, Some(&mut || panic!("replay")))
            .is_err()
    );
    assert!(t.build(&claim).is_err());
    assert!(
        before_start(
            &t.owner,
            t.owner.vault_epoch(),
            &t.pin,
            &t.run,
            &t.task,
            &claim.dispatch_id
        )
        .is_err()
    );
    let s = t.owner.store_guard().unwrap();
    for query in [
        "SELECT group_concat(value_json) FROM settings",
        "SELECT group_concat(projection_json) FROM events",
    ] {
        let raw: String = s.conn.query_row(query, [], |r| r.get(0)).unwrap();
        for secret in [
            NAME,
            OTHER,
            "public excerpt",
            "fn greet",
            "untrustedReadOnlyWorkspace",
        ] {
            assert!(!raw.contains(secret));
        }
    }
    let count:i64=s.conn.query_row("SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'
        AND json_extract(projection_json,'$.count')=2 AND json_extract(projection_json,'$.readOnlySnapshot')=1",[],|r|r.get(0)).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn r421_source_replacement_same_content_or_post_approval_drift_prevents_release() {
    for point in ["before", "after", "queued"] {
        let t = setup();
        let decision = confirm(&select(&t));
        let change = || {
            fs::rename(t.root.join(OTHER), t.root.join("old.rs")).unwrap();
            fs::write(t.root.join(OTHER), CODE).unwrap();
        };
        if point == "before" {
            change();
            assert!(t.authorize(&decision).is_err());
            continue;
        }
        let claim = t.activate_with(decision);
        let frame = t.build(&claim).unwrap().0;
        change();
        assert!(
            before_start(
                &t.owner,
                t.owner.vault_epoch(),
                &t.pin,
                &t.run,
                &t.task,
                &claim.dispatch_id
            )
            .is_err()
        );
        if point == "queued" {
            assert!(
                frame
                    .commit(
                        &t.owner,
                        &AtomicBool::new(true),
                        Some(&mut || panic!("replaced"))
                    )
                    .is_err()
            );
        } else {
            assert!(t.build(&claim).is_err());
        }
    }
}

#[test]
fn r421_cancelled_queued_or_replaced_actor_never_publishes_a_workspace() {
    for change in [
        "request", "bytes", "vault", "dispatch", "lease", "grant", "plan", "expired",
    ] {
        let t = setup();
        let claim = active(&t);
        let (mut frame, _) = t.build(&claim).unwrap();
        let live = AtomicBool::new(change != "request");
        let update = |sql| {
            t.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap()
        };
        match change {
            "request" => {}
            "bytes" => frame.snapshot.as_mut().unwrap()[0] ^= 1,
            "vault" => {
                t.owner.on_vault_locked(now_ms()).unwrap();
                t.owner.on_vault_unlocked();
            }
            "lease" => {
                t.owner.leases.revoke_for_dispatch(&claim.dispatch_id);
            }
            "dispatch" => {
                update("UPDATE dispatches SET state='stopping'");
            }
            "grant" => {
                update("UPDATE grants SET revoked_at=1");
            }
            "plan" => {
                update("UPDATE runs SET pinned_repo_root='elsewhere'");
            }
            "expired" => {
                for item in t.owner.acp_documents.pending.lock().unwrap().values_mut() {
                    item.issued -= TTL_MS;
                }
            }
            _ => unreachable!(),
        }
        assert!(
            frame
                .commit(&t.owner, &live, Some(&mut || panic!("stale snapshot")))
                .is_err(),
            "{change}"
        );
        let s = t.owner.store_guard().unwrap();
        let n: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
    }
}

#[test]
fn r421_denied_kernel_grant_keeps_the_single_durable_intent_and_prevents_retry() {
    let t = setup();
    let claim = active(&t);
    let frame = t.build(&claim).unwrap().0;
    let duplicate = t.build(&claim).unwrap().0;
    let live = AtomicBool::new(true);
    let mut attempts = 0;
    assert!(
        frame
            .commit(
                &t.owner,
                &live,
                Some(&mut || {
                    attempts += 1;
                    false
                })
            )
            .is_err()
    );
    assert_eq!(attempts, 1);
    assert!(
        duplicate
            .commit(&t.owner, &live, Some(&mut || panic!("no retry")))
            .is_err()
    );
    assert!(t.build(&claim).is_err());
    let s = t.owner.store_guard().unwrap();
    let n: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn r421_expired_local_authority_cannot_downgrade_or_survive_backup() {
    let t = setup();
    let claim = active(&t);
    let frame = t.build(&claim).unwrap().0;
    t.owner.acp_documents.revoke();
    assert!(t.build(&claim).is_err());
    assert!(
        frame
            .commit(
                &t.owner,
                &AtomicBool::new(true),
                Some(&mut || panic!("lost authority"))
            )
            .is_err()
    );
    let file = t.root.join("backup.db");
    t.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&file)
        .unwrap();
    let db = rusqlite::Connection::open(&file).unwrap();
    let n: i64 = db
        .query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'acp.text.plan.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn r686_the_first_group_receipt_is_produced_only_after_one_complete_snapshot_grant() {
    for mode in [MODE, "macos-wasi-workspace-v1"] {
        for release in [false, true] {
            let t = Test::mode(mode);
            fs::write(t.root.join(OTHER), CODE).unwrap();
            let c = active(&t);
            let (input, _) = t.build(&c).unwrap();
            let mut calls = 0;
            let live = AtomicBool::new(true);
            let result = input.commit_recorded(
                &t.owner,
                &live,
                Some(&mut || {
                    calls += 1;
                    release
                }),
            );
            assert_eq!(calls, 1);
            assert_eq!(result.is_ok(), release);
            assert!(
                input
                    .commit_recorded(
                        &t.owner,
                        &live,
                        Some(&mut || panic!("no second publication"))
                    )
                    .is_err()
            );
            if let Ok(initial) = result {
                let evidence = json!(initial.evidence);
                assert_eq!(evidence["kind"], "snapshot");
                assert_eq!(evidence["files"], 2);
                assert_eq!(evidence.as_object().unwrap().len(), 3);
                for name in [
                    NAME,
                    OTHER,
                    "public excerpt",
                    "fn greet",
                    "project",
                    "descriptor",
                ] {
                    assert!(!evidence.to_string().contains(name));
                }
                fs::remove_file(t.root.join(OTHER)).unwrap();
                let store = t.owner.store_guard().unwrap();
                assert!(initial.current(&store, &t.owner, &c, &t.pin));
                store
                    .conn
                    .execute("DELETE FROM settings WHERE key=?1", [key(&t.task)])
                    .unwrap();
                assert!(!initial.current(&store, &t.owner, &c, &t.pin));
            }
        }
    }
}
