use super::*;

#[path = "provider_next_window_tests.rs"]
mod upcoming;

fn stage(root: &Path, f: &Fixture, expiry: i64) {
    provision(root, f, None, f.identity(), b"first");
    let cert = json!({"identity":f.identity(),"credentialSha256":hex::encode(Sha256::digest(b"first")),
        "validFromMs":0,"validUntilMs":expiry});
    write_private_file(
        &root.join("provider-login/claude-code/credential.proof.json"),
        f.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes(),
    )
    .unwrap();
    provision(root, f, Some("next-login"), successor(f), b"second");
}

fn successor(f: &Fixture) -> Value {
    let mut next = f.identity();
    next["proofId"] = json!("only-next");
    next["generation"] = json!(4);
    next
}

fn rotation(status: &Value, cancel: bool) -> accounts::Request {
    let action = if cancel {
        json!({"kind":"cancel"})
    } else {
        json!({"kind":"schedule","slotRef":status["items"][1]["slotRef"]})
    };
    serde_json::from_value(json!({"generation":"g","provider":PROVIDER,
        "rotate":{"confirmed":true,"review":status["review"],"action":action}}))
    .unwrap()
}

fn inspect(s: &OrchestrationService, at: i64) -> String {
    let store = s.store_guard().unwrap();
    store
        .conn
        .query_row(
            "SELECT json_extract(value_json,'$.login.identity.proofId')
        FROM settings WHERE key='provider.choice.v1.claude-code' AND updated_at<=?1",
            [at],
            |row| row.get(0),
        )
        .unwrap()
}

fn schedule(s: &OrchestrationService) -> Value {
    let view = catalog(s);
    accounts::execute(s, "main", s.vault_epoch(), rotation(&view, false)).unwrap()
}

#[test]
fn r113_approved_identity_rolls_once_at_its_signed_expiry_without_touching_prior_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let f = Fixture::new();
    let expiry = now_ms() + 360000;
    stage(root, &f, expiry);
    let svc = OrchestrationService::open_persistent(root, "g").unwrap();
    let initial = catalog(&svc);
    assert_eq!(initial["items"][1]["rotateAtMs"], expiry);
    let epoch = svc.vault_epoch();
    assert!(accounts::execute(&svc, "detached", epoch, rotation(&initial, false)).is_err());
    let booked = schedule(&svc);
    assert_eq!(booked["items"][0]["active"], true);
    assert_eq!(booked["rotation"]["slotRef"], booked["items"][1]["slotRef"]);
    assert_eq!(booked["rotation"]["atMs"], expiry);
    assert_eq!(
        booked["rotationReceipt"],
        json!({"kind":"schedule","review":initial["review"],
        "atMs":expiry,"slotRef":initial["items"][1]["slotRef"]})
    );
    for secret in ["next-login", "only-next", "verified-a", "credential.json"] {
        assert!(!booked.to_string().contains(secret));
    }
    assert!(accounts::execute(&svc, "main", epoch, choose(&booked, 1)).is_err());
    assert!(accounts::execute(&svc, "main", epoch, rotation(&initial, false)).is_err());
    let first = svc
        .commit(|s| {
            let now = now_ms();
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "test".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now,
            )?;
            s.set_budget_policy("account:verified-a", 100, None, now)?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "task".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({"estimatedTurnNano":"20","turnMode":"strict"}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now,
            )?;
            let claim = gate::claim(s, true, expiry - 1)?.unwrap();
            Ok(claim.0.dispatch_id)
        })
        .unwrap();
    assert_eq!(inspect(&svc, expiry), "proof-7");
    svc.commit(|s| {
        gate::claim(s, true, expiry)?;
        gate::claim(s, true, expiry + 1)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(inspect(&svc, expiry + 1), "only-next");
    let after = catalog(&svc);
    assert!(after["rotation"].is_null());
    assert_eq!(after["items"][0]["active"], true);
    assert_eq!(after["items"][0]["credentialGeneration"], "4");
    let store = svc.store_guard().unwrap();
    let original: String = store
        .conn
        .query_row(
            "SELECT json_extract(identity_json,'$.proofId')
        FROM dispatch_billing_pins WHERE dispatch_id=?1",
            [&first],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(original, "proof-7");
    assert!(accounts::login_for(&store, root, PROVIDER, Some(&first), expiry).is_err());
    let count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE event_type='provider.rotation_applied'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn r113_cancel_and_backup_invalidate_pending_changes_across_vault_epochs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let f = Fixture::new();
    let expiry = now_ms() + 360000;
    stage(root, &f, expiry);
    let svc = OrchestrationService::open_persistent(root, "g").unwrap();
    let epoch = svc.vault_epoch();
    let booked = schedule(&svc);
    let backup = root.join("snapshot.db");
    svc.store_guard().unwrap().backup_to_path(&backup).unwrap();
    let restored = OrchestrationStore::open(&backup, "g").unwrap();
    let value: String = restored
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key='provider.choice.v1.claude-code'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let object: Value = serde_json::from_str(&value).unwrap();
    assert!(object.get("rotation").is_none());
    assert_eq!(object["suspended"], true);
    svc.on_vault_locked(now_ms()).unwrap();
    assert!(accounts::execute(&svc, "main", epoch, rotation(&booked, true)).is_err());
    svc.on_vault_unlocked();
    assert!(accounts::execute(&svc, "main", svc.vault_epoch(), rotation(&booked, true)).is_err());
    let fresh = catalog(&svc);
    let cancelled =
        accounts::execute(&svc, "main", svc.vault_epoch(), rotation(&fresh, true)).unwrap();
    assert!(cancelled["rotation"].is_null());
    assert_eq!(
        cancelled["rotationReceipt"],
        json!({"kind":"cancel","review":fresh["review"],
        "atMs":expiry,"slotRef":fresh["rotation"]["slotRef"]})
    );
    svc.commit(|s| {
        gate::claim(s, true, expiry)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(inspect(&svc, expiry), "proof-7");
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, expiry).is_err()
    );
}

#[test]
fn r113_crossed_accounts_changed_credentials_and_revocations_do_not_rotate() {
    for condition in ["different", "replaced", "revoked", "removed"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let f = Fixture::new();
        let expiry = now_ms() + 360000;
        stage(root, &f, expiry);
        let svc = OrchestrationService::open_persistent(root, "g").unwrap();
        if condition == "different" {
            let mut other = second(&f);
            other["generation"] = json!(4);
            provision(root, &f, Some("next-login"), other, b"substitute");
            let preview = catalog(&svc);
            assert!(preview["items"][1].get("rotateAtMs").is_none());
            assert!(
                accounts::execute(&svc, "main", svc.vault_epoch(), rotation(&preview, false))
                    .is_err()
            );
            continue;
        }
        schedule(&svc);
        match condition {
            "replaced" => provision(root, &f, Some("next-login"), successor(&f), b"substitute"),
            "revoked" => f.pin(true),
            _ => std::fs::remove_file(
                root.join("provider-login/claude-code/accounts/next-login/credential.json"),
            )
            .unwrap(),
        }
        assert_eq!(catalog(&svc)["rotation"]["available"], false);
        svc.commit(|s| {
            gate::claim(s, true, expiry)?;
            Ok(())
        })
        .unwrap();
        let report = catalog(&svc);
        assert!(report["rotation"].is_null());
        assert_eq!(report["requiresSelection"], true);
        assert!(
            accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, expiry).is_err()
        );
    }
}
