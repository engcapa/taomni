use super::*;

#[test]
fn r846_separate_owner_subscription_private_scope_and_new_consent_are_required_for_each_copy() {
    let f = source(4, None);
    let sub = account(&f);
    let other = account(&f);
    let detached = f.owner.subscribe("detached-notes").unwrap().subscription_id;
    let ask = json!({"type":"inspect","worktreeId":ID});
    assert!(
        f.call("detached-notes", command(&sub, ask.clone()))
            .is_err()
    );
    assert!(send(&f, &detached, ask.clone()).is_err());
    let offer = inspect_copy(&f, &sub);
    assert!(send(&f, &other, read_copy(&offer)).is_err());
    let mut denied = read_copy(&offer);
    denied["confirmed"] = json!(false);
    assert!(send(&f, &sub, denied).is_err());
    let mut path = read_copy(&offer);
    path["path"] = json!("report.public.txt");
    assert!(send(&f, &sub, path).is_err());
    let view = preview(&f, &sub);
    assert!(send(&f, &other, save_copy(&view)).is_err());
    for key in ["acknowledgePublic", "acknowledgePrivateCopy", "confirmed"] {
        let mut action = save_copy(&view);
        action[key] = json!(false);
        assert!(send(&f, &sub, action).is_err(), "{key}");
    }
    for key in [
        "text", "path", "output", "digest", "mode", "objectId", "owner", "cleanup",
    ] {
        let mut action = save_copy(&view);
        action[key] = json!("untrusted");
        assert!(send(&f, &sub, action).is_err(), "{key}");
    }
    for key in ["position", "worktreeId", "operationId"] {
        let current = preview(&f, &sub);
        let mut altered = save_copy(&current);
        altered[key] = match key {
            "position" => json!(1),
            "worktreeId" => json!("wt-other"),
            _ => json!(Uuid::new_v4().to_string()),
        };
        assert!(send(&f, &sub, altered).is_err());
    }
    assert!(record(&f).is_none());
    assert!(!destination(&f, &view).exists());
    active(&f);
}

#[test]
fn r846_dismissal_other_reviews_expiry_and_restart_invalidate_stage_approval_without_cleanup() {
    let f = source(2, None);
    let sub = account(&f);
    let draft = preview(&f, &sub);
    let cancel = json!({"type":"dismiss","review":draft["review"]});
    assert!(stage(&f, cancel.clone()).is_err());
    send(&f, &sub, cancel.clone()).unwrap();
    assert!(send(&f, &sub, cancel).is_err());
    assert!(send(&f, &sub, save_copy(&draft)).is_err());
    let lost = preview(&f, &sub);
    let old = start(&f);
    assert!(send(&f, &sub, save_copy(&lost)).is_err());
    assert!(send(&f, &sub, read_copy(&old)).is_err());
    let expired = preview(&f, &sub);
    f.set(
        "UPDATE settings SET value_json=json_set(value_json,'$.created',1)
           WHERE key='artifact.retire.v1.reconcile'",
    );
    assert!(send(&f, &sub, save_copy(&expired)).is_err());
    let interrupted = preview(&f, &sub);
    let f = reopen(f);
    let fresh = account(&f);
    assert!(send(&f, &fresh, save_copy(&interrupted)).is_err());
    let revoked = preview(&f, &fresh);
    assert!(f.owner.unsubscribe(&fresh));
    assert!(send(&f, &fresh, save_copy(&revoked)).is_err());
    let latest = account(&f);
    let next = preview(&f, &latest);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(send(&f, &latest, save_copy(&next)).is_err());
    for view in [draft, lost, expired, interrupted, revoked, next] {
        assert!(!destination(&f, &view).parent().unwrap().exists());
    }
    assert!(record(&f).is_none());
    active(&f);
}

#[test]
fn r846_replacing_any_original_evidence_even_with_equal_bytes_cannot_create_a_private_copy() {
    for issue in [
        "index",
        "loose",
        "permissions",
        "alternates",
        "hardlink",
        "symlink",
        "directory",
        "content",
        "other-file",
        "extra",
        "locked",
        "index-lock",
        "reference",
        "head",
    ] {
        let f = source(3, Some(b"disk"));
        let sub = account(&f);
        let view = preview(&f, &sub);
        let object = object_path(&f, TEXT.as_bytes());
        let replace = |file: &Path, mode| {
            let bytes = fs::read(file).unwrap();
            fs::rename(file, file.with_extension("prior")).unwrap();
            create(file, &bytes, mode);
        };
        match issue {
            "index" => replace(&path(&f), 0o600),
            "loose" => replace(&object, 0o400),
            "permissions" => private(&object, 0o600),
            "alternates" => {
                let info = f.origin.repo.common.join("objects/info");
                fs::create_dir(&info).unwrap();
                private(&info, 0o700);
                create(&info.join("alternates"), b"other", 0o600);
            }
            "hardlink" => fs::hard_link(&object, object.with_extension("other")).unwrap(),
            "symlink" => {
                let before = object.with_extension("other");
                fs::rename(&object, &before).unwrap();
                symlink(before, object).unwrap();
            }
            "directory" => private(object.parent().unwrap(), 0o777),
            "content" => {
                let file = f.origin.checkout.join(NOTE);
                fs::write(&file, b"new text").unwrap();
                fs::write(file, b"disk").unwrap();
            }
            "other-file" => replace(&f.origin.checkout.join("guide.txt"), 0o600),
            "extra" => create(&f.origin.checkout.join(".extra"), b"other", 0o600),
            "locked" => create(&path(&f).with_file_name("locked"), b"hold", 0o600),
            "index-lock" => create(&path(&f).with_file_name("index.lock"), b"", 0o600),
            "reference" => replace(&f.origin.repo.common.join(REFERENCE), 0o600),
            _ => replace(&path(&f).with_file_name("HEAD"), 0o600),
        }
        assert!(send(&f, &sub, save_copy(&view)).is_err(), "{issue}");
        assert!(send(&f, &sub, save_copy(&view)).is_err());
        assert!(record(&f).is_none());
        assert!(!destination(&f, &view).exists());
        active(&f);
    }
}

#[test]
fn r846_only_a_matching_quarantined_overlapping_dispatch_and_original_publication_can_publish() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'",
        "UPDATE audit_log SET result='replaced' WHERE policy='worktree.staging.hold.v1'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.proof.recovery')
          WHERE key='artifact.retire.v1.index.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.stageHold','unresolved')
          WHERE key='worktree.cleanup.v1.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.detached',true)
          WHERE key='worktree.cleanup.v1.wt-d-1'",
        "UPDATE worktree_artifacts SET completeness='partial'",
        "UPDATE worktrees SET quarantined=0",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE tasks SET active_dispatch_id='d-1'",
        "DELETE FROM events WHERE event_type='run.archived'",
    ] {
        let f = source(4, None);
        let sub = account(&f);
        let view = preview(&f, &sub);
        f.set(sql);
        assert!(send(&f, &sub, save_copy(&view)).is_err(), "{sql}");
        assert!(!destination(&f, &view).exists());
        assert!(record(&f).is_none());
    }
}

#[test]
fn r846_collisions_and_redirects_leave_the_approved_target_unconfirmed_and_never_replay() {
    for redirect in [true, false] {
        let f = source(4, None);
        let sub = account(&f);
        let view = preview(&f, &sub);
        let output = destination(&f, &view);
        let directory = output.parent().unwrap();
        let other = f._temp.path().canonicalize().unwrap().join("original");
        fs::create_dir(&other).unwrap();
        private(&other, 0o700);
        create(&other.join("public.txt"), b"other", 0o600);
        if redirect {
            symlink(&other, directory).unwrap();
        } else {
            fs::rename(&other, directory).unwrap();
        }
        assert!(send(&f, &sub, save_copy(&view)).is_err());
        let reserved = record(&f).unwrap();
        assert_eq!(reserved["operation"], view["operationId"]);
        assert!(reserved["stored"].is_null());
        assert_eq!(fs::read(&output).unwrap(), b"other");
        let f = reopen(f);
        let owner = account(&f);
        let protected = inspect_copy(&f, &owner);
        assert_eq!(protected["status"], "uncertain");
        assert_eq!(protected["operationId"], view["operationId"]);
        assert!(protected.get("review").is_none());
        assert!(send(&f, &owner, save_copy(&view)).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"other");
        active(&f);
    }
}

#[test]
fn r846_audit_failure_before_or_after_the_actual_file_write_never_retries_the_authorization() {
    for before in [false, true] {
        let f = source(2, None);
        let sub = account(&f);
        let view = preview(&f, &sub);
        let effect = if before { "authorized" } else { "stored" };
        f.set(&format!(
            "CREATE TRIGGER no_copy BEFORE INSERT ON audit_log
            WHEN NEW.policy='{POLICY}' AND NEW.decision='{effect}'
            BEGIN SELECT RAISE(ABORT,'owner receipt interrupted'); END"
        ));
        assert!(send(&f, &sub, save_copy(&view)).is_err());
        assert!(send(&f, &sub, save_copy(&view)).is_err());
        let out = destination(&f, &view);
        assert_eq!(out.exists(), !before);
        let f = reopen(f);
        let owner = account(&f);
        let next = inspect_copy(&f, &owner);
        if before {
            assert!(record(&f).is_none());
            assert_eq!(next["status"], "scope");
            assert_ne!(next["review"], view["review"]);
        } else {
            assert_eq!(next["status"], "uncertain");
            assert_eq!(next["operationId"], view["operationId"]);
            assert_eq!(fs::read_to_string(out).unwrap(), TEXT);
            assert!(next.get("text").is_none());
        }
        active(&f);
    }
}

#[test]
fn r846_changed_or_unpaired_saved_copy_never_releases_text_or_grants_a_second_effect() {
    for issue in [
        "replaced",
        "linked",
        "mode",
        "extra",
        "missing",
        "parent",
        "lost-audit",
        "ledger",
    ] {
        let f = source(3, None);
        let sub = account(&f);
        let view = preview(&f, &sub);
        send(&f, &sub, save_copy(&view)).unwrap();
        let home = destination(&f, &view);
        match issue {
            "lost-audit" => {
                f.set("DELETE FROM audit_log WHERE policy='worktree.staged.private.v1'")
            }
            "ledger" => {
                f.set("DELETE FROM settings WHERE key='artifact.retire.v1.staged-copy.wt-d-1'")
            }
            "linked" => fs::hard_link(&home, home.with_extension("link")).unwrap(),
            "mode" => private(&home, 0o644),
            "extra" => create(&home.with_extension("unexpected"), b"unexpected", 0o600),
            "parent" => private(home.parent().unwrap(), 0o755),
            "missing" => fs::remove_file(&home).unwrap(),
            _ => {
                fs::rename(&home, home.with_extension("other")).unwrap();
                create(&home, TEXT.as_bytes(), 0o600);
                fs::remove_file(home.with_extension("other")).unwrap();
            }
        }
        let inspect = send(&f, &sub, json!({"type":"inspect","worktreeId":ID}));
        if matches!(issue, "lost-audit" | "ledger") {
            assert!(inspect.is_err());
        } else {
            let gate = inspect.unwrap();
            assert_eq!(gate["stored"], view["operationId"]);
            assert!(send(&f, &sub, read_copy(&gate)).is_err(), "{issue}");
        }
        assert!(send(&f, &sub, save_copy(&view)).is_err());
        active(&f);
    }
}

#[test]
fn r846_receipts_and_portable_agent_backups_never_contain_stage_text_paths_or_reusable_authority() {
    let f = source(4, None);
    let sub = account(&f);
    let scope = inspect_copy(&f, &sub);
    let view = send(&f, &sub, read_copy(&scope)).unwrap();
    let before = read(&f.owner.store_guard().unwrap(), TICKET)
        .unwrap()
        .unwrap();
    let receipt = send(&f, &sub, save_copy(&view)).unwrap();
    let local = record(&f).unwrap();
    let copy = f._temp.path().canonicalize().unwrap().join("backup.db");
    let audit: String = {
        let db = f.owner.store_guard().unwrap();
        db.backup_to_path(&copy).unwrap();
        db.conn
            .query_row(
                "SELECT group_concat(result) FROM audit_log WHERE policy=?1",
                [POLICY],
                |r| r.get(0),
            )
            .unwrap()
    };
    let snapshot = rusqlite::Connection::open(&copy).unwrap();
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let raw = fs::read(&copy).unwrap();
    assert!(!raw.windows(TEXT.len()).any(|w| w == TEXT.as_bytes()));
    for value in [
        scope.to_string(),
        receipt.to_string(),
        before.to_string(),
        local.to_string(),
        audit,
    ] {
        for hidden in [
            TEXT,
            "Reviewed public",
            NOTE,
            BRANCH,
            REFERENCE,
            TREE,
            f.origin.checkout.to_str().unwrap(),
        ] {
            assert!(!value.contains(hidden), "{hidden}");
        }
    }
    assert_eq!(fs::read_to_string(destination(&f, &view)).unwrap(), TEXT);
    active(&f);
}
