//! Distinct original approvals, stale indexes and irreversible effect
//! boundaries for the owner-selected conflict side.
use super::*;

fn no_copy(f: &Fixture, side: &str, v: &Value) {
    assert!(record(f, side).is_none());
    assert!(!destination(f, v).parent().unwrap().exists());
}

#[test]
fn r906_conflict_recovery_does_not_accept_comparison_normal_stage_or_foreign_side_authority() {
    let f = complete(4, None);
    let sub = subscriber(&f);
    let check = json!({"type":"inspect","worktreeId":ID});
    let request = command(&sub, "ours", check.clone());
    for variant in [
        json!(null),
        json!({"ours":null}),
        json!("Ours"),
        json!("stage0"),
        json!(""),
        json!(2),
    ] {
        let mut altered = request.clone();
        altered["side"] = variant;
        assert!(f.call("main", altered).is_err());
    }
    let mut missing = request.clone();
    missing.as_object_mut().unwrap().remove("side");
    assert!(f.call("main", missing).is_err());
    assert!(f.call("detached", request).is_err());
    assert!(scoped(&f, "other", "ours", check.clone()).is_err());
    assert_eq!(send(&f, &sub, check).unwrap()["status"], "unavailable");
    let observation = begin(&f, &sub);
    let fake = json!({"type":"review","worktreeId":ID,"position":2,
        "review":observation["review"],"confirmed":true});
    assert!(scoped(&f, &sub, "ours", fake).is_err());
    let scope = offer(&f, &sub, "ours");
    assert!(scoped(&f, &sub, "base", read_copy(&scope)).is_err());
    assert!(send(&f, &sub, read_copy(&scope)).is_err());
    assert!(run(&f, &sub, confirm("compare", &scope)).is_err());
    let pending = view(&f, &sub, "ours");
    let save = save_copy(&pending);
    for other in ["base", "theirs"] {
        assert!(scoped(&f, &sub, other, save.clone()).is_err());
        assert!(
            scoped(
                &f,
                &sub,
                other,
                json!({"type":"dismiss","review":pending["review"]})
            )
            .is_err()
        );
    }
    assert!(send(&f, &sub, save.clone()).is_err());
    assert!(scoped(&f, "unrelated", "ours", save.clone()).is_err());
    assert!(f.call("other", command(&sub, "ours", save)).is_err());
    no_copy(&f, "ours", &pending);
    active(&f);
}

#[test]
fn r906_conflict_save_has_no_caller_path_payload_or_cleanup_and_requires_each_current_decision() {
    let f = complete(2, Some(WORKING));
    let sub = subscriber(&f);
    let ask = offer(&f, &sub, "theirs");
    let mut no = read_copy(&ask);
    no["confirmed"] = json!(false);
    assert!(scoped(&f, &sub, "theirs", no).is_err());
    let draft = view(&f, &sub, "theirs");
    for field in [
        "path",
        "target",
        "objectId",
        "name",
        "output",
        "mode",
        "digest",
        "stage",
        "keep",
        "cleanup",
        "reviewedEntries",
        "overwrite",
        "body",
        "text",
        "side",
    ] {
        let mut cmd = save_copy(&draft);
        cmd[field] = json!("other");
        assert!(scoped(&f, &sub, "theirs", cmd).is_err(), "{field}");
    }
    for field in ["confirmed", "acknowledgePublic", "acknowledgePrivateCopy"] {
        let mut cmd = save_copy(&draft);
        cmd[field] = json!(false);
        assert!(scoped(&f, &sub, "theirs", cmd).is_err());
    }
    for (field, invalid) in [
        ("review", json!(Uuid::new_v4().to_string())),
        ("operationId", json!(Uuid::new_v4().to_string())),
        ("position", json!(1)),
        ("worktreeId", json!("wt-other")),
    ] {
        let current = view(&f, &sub, "base");
        let mut cmd = save_copy(&current);
        cmd[field] = invalid;
        assert!(scoped(&f, &sub, "base", cmd).is_err());
        no_copy(&f, "base", &current);
    }
    no_copy(&f, "theirs", &draft);
    assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
    active(&f);
}

#[test]
fn r906_dismiss_change_of_target_expiry_restart_and_lock_end_all_conflict_decisions() {
    let f = complete(3, None);
    let sub = subscriber(&f);
    let first = view(&f, &sub, "base");
    let dismiss = json!({"type":"dismiss","review":first["review"]});
    let cancelled = scoped(&f, &sub, "base", dismiss.clone()).unwrap();
    assert_eq!(cancelled["side"], "base");
    assert_eq!(cancelled["status"], "dismissed");
    assert!(scoped(&f, &sub, "base", dismiss).is_err());
    assert!(scoped(&f, &sub, "base", save_copy(&first)).is_err());
    let second = view(&f, &sub, "base");
    let changed = view(&f, &sub, "theirs");
    assert!(scoped(&f, &sub, "base", save_copy(&second)).is_err());
    begin(&f, &sub);
    assert!(scoped(&f, &sub, "theirs", save_copy(&changed)).is_err());
    let expired = view(&f, &sub, "base");
    f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'");
    assert!(scoped(&f, &sub, "base", save_copy(&expired)).is_err());
    let pending = view(&f, &sub, "base");
    let f = reopen(f);
    let fresh = subscriber(&f);
    assert!(scoped(&f, &fresh, "base", save_copy(&pending)).is_err());
    let revoked = view(&f, &fresh, "base");
    assert!(f.owner.unsubscribe(&fresh));
    let latest = subscriber(&f);
    assert!(scoped(&f, &latest, "base", save_copy(&revoked)).is_err());
    let locked = view(&f, &latest, "base");
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(scoped(&f, &latest, "base", save_copy(&locked)).is_err());
    for decision in [first, second, changed, expired, pending, revoked, locked] {
        no_copy(&f, decision["side"].as_str().unwrap(), &decision);
    }
    active(&f);
}

#[test]
fn r906_conflict_side_rechecks_other_objects_disk_permissions_and_registration_after_preview() {
    for issue in [
        "index",
        "chosen",
        "other",
        "base",
        "other-hardlink",
        "disk",
        "sibling",
        "reference",
        "locked",
        "index-lock",
        "alternate",
        "mode",
        "redirect",
    ] {
        let f = complete(4, Some(WORKING));
        let sub = subscriber(&f);
        let draft = view(&f, &sub, "ours");
        let displaced = f._temp.path().join("held");
        let replace = |path: &Path, mode: u32| {
            let content = fs::read(path).unwrap();
            fs::rename(path, &displaced).unwrap();
            create(path, &content, mode);
        };
        let other = object_path(&f, THIRD);
        match issue {
            "index" => replace(&path(&f), 0o600),
            "chosen" => replace(&object_path(&f, SECOND), 0o400),
            "base" => replace(&object_path(&f, FIRST), 0o400),
            "other" => replace(&other, 0o400),
            "other-hardlink" => fs::hard_link(&other, &displaced).unwrap(),
            "mode" => private(&other, 0o600),
            "disk" => replace(&f.origin.checkout.join(NAME), 0o600),
            "sibling" => replace(&f.origin.checkout.join("guide.txt"), 0o600),
            "reference" => replace(&f.origin.repo.common.join(REFERENCE), 0o600),
            "locked" => create(&path(&f).with_file_name("locked"), b"protected", 0o600),
            "index-lock" => create(&path(&f).with_file_name("index.lock"), b"", 0o600),
            "alternate" => {
                let folder = f.origin.repo.common.join("objects/info");
                fs::create_dir_all(&folder).unwrap();
                private(&folder, 0o700);
                create(&folder.join("alternates"), b"other", 0o600);
            }
            _ => {
                fs::rename(&other, &displaced).unwrap();
                symlink(&displaced, &other).unwrap();
            }
        }
        assert!(
            scoped(&f, &sub, "ours", save_copy(&draft)).is_err(),
            "{issue}"
        );
        assert!(scoped(&f, &sub, "ours", save_copy(&draft)).is_err());
        no_copy(&f, "ours", &draft);
        active(&f);
    }
}

#[test]
fn r906_legacy_metadata_with_a_guessed_presence_mask_cannot_attest_to_original_object_bytes() {
    let mut f = prepared(4, NAME, [Some(FIRST), Some(SECOND), Some(THIRD)], None, "");
    let (before, _) = boundary(&f, false);
    let (after, published) = boundary(&f, true);
    let mut metadata: IndexWitness = serde_json::from_value(json!(before)).unwrap();
    assert!(metadata.pair(&after, published));
    assert!(metadata.conflict_slot(ConflictSide::Ours).is_none());
    let mut forged = json!(metadata);
    forged["conflicts"]["sides"] = json!([2, 7]);
    let forged: IndexWitness = serde_json::from_value(forged).unwrap();
    // Even a syntactically paired fixture with the former unbound
    // publication digest cannot pass the independent compressed proof.
    f.owner
        .commit(|s| ledger::publish(s, &Entry::retained(s, ID)?, &forged))
        .unwrap();
    unresolved(&mut f);
    let sub = subscriber(&f);
    let check = offer(&f, &sub, "ours");
    assert_eq!(check["status"], "scope");
    assert!(scoped(&f, &sub, "ours", read_copy(&check)).is_err());
    assert!(record(&f, "ours").is_none());
    active(&f);
}

#[test]
fn r906_published_hold_dispatch_or_archival_changes_block_a_previously_approved_side() {
    for query in [
        "DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'",
        "UPDATE audit_log SET result='overlap' WHERE policy='worktree.staging.hold.v1'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.proof.conflicts.sides') WHERE key='artifact.retire.v1.index.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.stageHold','overlap') WHERE key='worktree.cleanup.v1.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.detached',true) WHERE key='worktree.cleanup.v1.wt-d-1'",
        "UPDATE worktree_artifacts SET completeness='partial'",
        "UPDATE worktrees SET quarantined=0",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE tasks SET active_dispatch_id='d-1'",
        "DELETE FROM events WHERE event_type='run.archived'",
    ] {
        let f = complete(2, None);
        let sub = subscriber(&f);
        let draft = view(&f, &sub, "base");
        f.set(query);
        assert!(
            scoped(&f, &sub, "base", save_copy(&draft)).is_err(),
            "{query}"
        );
        no_copy(&f, "base", &draft);
    }
}

#[test]
fn r906_collision_or_redirect_after_reservation_never_overwrites_or_replays_a_private_copy() {
    for link in [false, true] {
        let f = complete(3, None);
        let sub = subscriber(&f);
        let draft = view(&f, &sub, "theirs");
        let out = destination(&f, &draft);
        let dir = out.parent().unwrap();
        let other = f._temp.path().join("other");
        fs::create_dir(&other).unwrap();
        private(&other, 0o700);
        create(&other.join("public.txt"), b"outside", 0o600);
        if link {
            symlink(&other, dir).unwrap();
        } else {
            fs::rename(&other, dir).unwrap();
        }
        assert!(scoped(&f, &sub, "theirs", save_copy(&draft)).is_err());
        assert!(record(&f, "theirs").unwrap()["stored"].is_null());
        let f = reopen(f);
        let latest = subscriber(&f);
        let check = offer(&f, &latest, "theirs");
        assert_eq!(check["status"], "uncertain");
        assert_eq!(check["operationId"], draft["operationId"]);
        assert!(check.get("review").is_none());
        assert!(scoped(&f, &latest, "theirs", save_copy(&draft)).is_err());
        assert_eq!(fs::read(out).unwrap(), b"outside");
        assert!(record(&f, "ours").is_none());
        active(&f);
    }
}

#[test]
fn r906_saved_conflict_receipts_require_the_same_scope_exact_private_copy_and_both_audits() {
    for issue in [
        "lost-audit",
        "lost-setting",
        "cross-side",
        "replaced",
        "mode",
        "extra",
    ] {
        let f = complete(4, None);
        let sub = subscriber(&f);
        let draft = view(&f, &sub, "ours");
        scoped(&f, &sub, "ours", save_copy(&draft)).unwrap();
        let out = destination(&f, &draft);
        match issue {
            "lost-audit" => {
                f.set("DELETE FROM audit_log WHERE policy='worktree.conflict.private.v1'")
            }
            "lost-setting" => f.set(
                "DELETE FROM settings WHERE key='artifact.retire.v1.conflict-copy.ours.wt-d-1'",
            ),
            "cross-side" => f.set(
                "UPDATE settings SET key='artifact.retire.v1.conflict-copy.base.wt-d-1'
                WHERE key='artifact.retire.v1.conflict-copy.ours.wt-d-1'",
            ),
            "mode" => private(&out, 0o644),
            "extra" => create(&out.with_extension("extra"), b"other", 0o600),
            _ => {
                fs::rename(&out, f._temp.path().join("old-copy")).unwrap();
                create(&out, SECOND, 0o600);
            }
        }
        if let Ok(check) = scoped(&f, &sub, "ours", json!({"type":"inspect","worktreeId":ID})) {
            assert_eq!(check["stored"], draft["operationId"]);
            assert!(scoped(&f, &sub, "ours", read_copy(&check)).is_err());
        }
        if issue == "cross-side" {
            assert!(scoped(&f, &sub, "base", json!({"type":"inspect","worktreeId":ID})).is_err());
        }
        assert!(scoped(&f, &sub, "ours", save_copy(&draft)).is_err());
        active(&f);
    }
}

#[test]
fn r906_interrupted_copy_remains_unconfirmed_and_backup_has_no_conflict_rights_or_private_content()
{
    for fail in [false, true] {
        let f = complete(2, None);
        let sub = subscriber(&f);
        let draft = view(&f, &sub, "ours");
        if fail {
            f.set(
                "CREATE TRIGGER block_save BEFORE INSERT ON audit_log
                WHEN NEW.policy='worktree.conflict.private.v1' AND NEW.decision='stored'
                BEGIN SELECT RAISE(ABORT,'lost decision'); END",
            );
        }
        let result = scoped(&f, &sub, "ours", save_copy(&draft));
        assert_eq!(result.is_err(), fail);
        assert_eq!(fs::read(destination(&f, &draft)).unwrap(), SECOND);
        let local = record(&f, "ours").unwrap();
        assert_eq!(local["stored"].is_null(), fail);
        let file = f._temp.path().join("snapshot.db");
        let audit: String = {
            let db = f.owner.store_guard().unwrap();
            db.backup_to_path(&file).unwrap();
            db.conn
                .query_row(
                    "SELECT group_concat(result) FROM audit_log WHERE policy=?1",
                    [POLICY],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let copied = rusqlite::Connection::open(&file).unwrap();
        assert_eq!(
            copied
                .query_row(
                    "SELECT count(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        drop(copied);
        let data = fs::read(&file).unwrap();
        for hidden in [FIRST, SECOND, THIRD, NAME.as_bytes()] {
            assert!(!data.windows(hidden.len()).any(|w| w == hidden));
            let plain = std::str::from_utf8(hidden).unwrap().trim();
            assert!(!audit.contains(plain));
            assert!(!local.to_string().contains(plain));
        }
        let f = reopen(f);
        let latest = subscriber(&f);
        let state = offer(&f, &latest, "ours");
        if fail {
            assert_eq!(state["status"], "uncertain");
            assert_eq!(state["operationId"], draft["operationId"]);
        } else {
            assert_eq!(state["stored"], draft["operationId"]);
        }
        assert!(scoped(&f, &latest, "ours", save_copy(&draft)).is_err());
        active(&f);
    }
}
