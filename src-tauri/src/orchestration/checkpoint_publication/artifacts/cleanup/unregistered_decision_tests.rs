use super::*;

#[test]
fn r606_approval_is_exclusive_to_the_original_desktop_owner_and_the_file_comparison_stage() {
    let f = isolated();
    let operation = action(json!({"type":"inspect","worktreeId":ID}));
    assert!(f.call("other", operation.clone()).is_err());
    for fault in [
        "device",
        "run",
        "dispatch",
        "epoch",
        "subject",
        "audience",
        "generation",
    ] {
        let mut owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let mut generation = "g";
        match fault {
            "device" => owner.device_id = None,
            "run" => owner.run_id = Some(f.run.clone()),
            "dispatch" => owner.dispatch_id = Some("d-1".into()),
            "epoch" => owner.epoch = Some(1),
            "subject" => owner.subject = "another".into(),
            "audience" => owner.audience = "another".into(),
            "generation" => generation = "changed",
            _ => unreachable!(),
        }
        assert!(crate::orchestration::artifact_retirement::execute(
            &f.owner,&owner,f.owner.vault_epoch(),
            json!({"generation":generation,"runId":f.run,"command":{"type":"cleanup","operation":operation}})
        ).is_err(),"{fault}");
    }
    for injected in [
        "path", "checkout", "admin", "lock", "repair", "drop", "files", "head", "branch",
    ] {
        let mut op = json!({"type":"inspect","worktreeId":ID});
        op[injected] = json!("injected");
        assert!(request(&f, op).is_err());
    }
    let initial = view(&f);
    for scope in ["registration", "retained"] {
        let dismiss = json!({"type":scope,"action":{"type":"dismiss","review":initial["review"]}});
        assert!(f.call("main", dismiss).is_err());
        assert!(
            f.call(
                "main",
                json!({"type":scope,"action":confirm("verify",&initial)})
            )
            .is_err()
        );
    }
    assert!(request(&f, confirm("record", &initial)).is_err());
    assert!(request(&f, confirm("verify", &initial)).is_err());
    assert!(stored(&f).is_none());
    active(&f);
}

#[test]
fn r606_cancellation_vault_replacement_expiry_and_audit_rollback_cannot_commit_even_a_matching_checkout()
 {
    for fault in [
        "cancel", "replace", "vault", "time", "restart", "task", "dispatch", "owner", "approval",
        "false", "mark", "audit",
    ] {
        let mut f = isolated();
        let original = saved(&f);
        let ready = check(&f);
        let mut command = confirm("record", &ready);
        match fault{
            "cancel"=>{request(&f,json!({"type":"dismiss","review":ready["review"]})).unwrap();},
            "replace"=>{view(&f);},
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();f.owner.on_vault_unlocked();},
            "time"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'"),
            "restart"=>restart(&mut f),
            "task"=>f.set("UPDATE tasks SET revision=revision+1"),
            "dispatch"=>f.set("UPDATE dispatches SET worktree_id='another-slot'"),
            "owner"=>f.set("UPDATE worktrees SET owner_dispatch_id='another'"),
            "approval"=>command["worktreeId"]=json!("wt-d-2"),
            "false"=>command["confirmed"]=json!(false),
            "mark"=>f.set("UPDATE settings SET updated_at=0 WHERE key LIKE 'artifact.retire.v1.retained.%'"),
            "audit"=>f.set("CREATE TEMP TRIGGER stop_witness BEFORE INSERT ON audit_log
                WHEN NEW.policy='worktree.unregistered.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;"),
            _=>unreachable!(),
        }
        assert!(request(&f, command).is_err(), "{fault}");
        assert!(stored(&f).is_none());
        assert_eq!(saved(&f), original);
        active(&f);
    }
}

#[test]
fn r606_preserved_result_stays_read_only_after_metadata_changes_missing_pairs_or_ambiguous_audit() {
    let f = isolated();
    let saved = record(&f);
    let first = stored(&f).unwrap();
    fs::write(f.origin.repo.common.join("unrelated"), "note").unwrap();
    let changed = check(&f);
    assert_eq!(changed["status"], "unregisteredChanged");
    assert!(changed["review"].is_null());
    assert_eq!(changed["previousAtMs"], saved["recordedAtMs"]);
    fs::write(f.origin.checkout.join("guide.txt"), "modified").unwrap();
    let changed = check(&f);
    assert_eq!(changed["reason"], "filesChanged");
    assert_eq!(changed["previousAtMs"], saved["recordedAtMs"]);
    assert_eq!(stored(&f), Some(first));
    for sql in [
        "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.unregistered.%'",
        "DELETE FROM audit_log WHERE policy='worktree.unregistered.v1'",
        "UPDATE settings SET updated_at=0 WHERE key LIKE 'artifact.retire.v1.unregistered.%'",
        "UPDATE settings SET value_json=json_set(value_json,'$.directoryPresent',json('false')) WHERE key LIKE 'artifact.retire.v1.unregistered.%'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='worktree.unregistered.v1'",
    ]{
        let f=isolated();
        record(&f);
        f.set(sql);
        assert_eq!(view(&f)["reason"],"unverified");
        assert_eq!(inspect(&f)["reason"],"otherReceipt");
        assert!(f.item().is_err());
        active(&f);
    }
}

#[test]
fn r606_backup_drops_the_local_link_and_approval_and_preserves_only_detached_cleanup() {
    let f = isolated();
    let done = record(&f);
    let path = f._temp.path().join("backups/unregistered.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let copy = rusqlite::Connection::open(&path).unwrap();
    let flags: (i64, bool, bool) = copy
        .query_row(
            "SELECT (SELECT count(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'),
         json_extract(value_json,'$.detached'), json_extract(value_json,'$.state')='pending'
         FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(flags, (0, true, true));
    let live = check(&f);
    assert_eq!(live["status"], "unregisteredSame");
    assert_eq!(live["previousAtMs"], done["recordedAtMs"]);
    active(&f);
}

#[test]
fn r606_displaced_identity_and_directory_inventory_limits_retain_the_checkout_without_a_partial_record()
 {
    let f = isolated();
    let common = &f.origin.repo.common;
    fs::set_permissions(common, fs::Permissions::from_mode(0o770)).unwrap();
    let refused = view(&f);
    assert_eq!(refused["reason"], "unsafeEntry");
    assert!(refused.get("review").is_none());
    assert!(stored(&f).is_none());
    active(&f);
    let f = isolated();
    let common = &f.origin.repo.common;
    for number in 0..513 {
        fs::write(common.join(format!("item-{number}")), []).unwrap();
    }
    let protected = check(&f);
    assert_eq!(protected["reason"], "limit");
    assert!(protected.get("files").is_none());
    assert!(stored(&f).is_none());
    let f = isolated();
    fs::rename(detached(&f), f.origin.repo.common.join("another-admin")).unwrap();
    let protected = check(&f);
    assert_eq!(protected["reason"], "conflict");
    assert!(stored(&f).is_none());
    active(&f);
}

#[test]
fn r606_peer_recheck_detects_in_place_changes_and_a_revoked_walk_never_reaches_publication() {
    let f = isolated();
    let o = &f.origin;
    let peer = o.repo.common.join("worktrees/peer");
    fs::create_dir(&peer).unwrap();
    fs::write(peer.join("gitdir"), "/unrelated/elsewhere/.git\n").unwrap();
    fs::write(peer.join("commondir"), "../..\n").unwrap();
    fs::write(peer.join("HEAD"), "ref: refs/heads/other\n").unwrap();
    let source = Anchor {
        repo: &o.repo.root,
        common: &o.repo.common,
        checkout: &o.checkout,
        repo_id: &o.repo.location,
        common_digest: &o.repo.identity,
        parent_id: &o.parent,
        checkout_id: &o.object,
        admin: &o.admin,
        admin_id: &o.admin_id,
        branch: &o.branch,
        head: &o.head,
    };
    let linked = serde_json::from_value(saved(&f).unwrap()["linked"].clone()).unwrap();
    let probe = source.unregistered(&linked).unwrap();
    assert!(matches!(
        probe.verify(&source, &mut || false),
        Err(Issue::Interrupted)
    ));
    let proof = probe.verify(&source, &mut || true).unwrap();
    assert!(proof.recheck(&source, &probe).is_ok());
    fs::write(peer.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap();
    assert!(proof.recheck(&source, &probe).is_err());
    assert_eq!(check(&f)["reason"], "conflict");
    assert!(stored(&f).is_none());
    active(&f);
}
