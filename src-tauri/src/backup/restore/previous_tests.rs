use super::*;
use serde_json::json;

fn owner() -> Origin {
    Origin {
        main: true,
        writable: true,
        unlocked: true,
        instance: "first".into(),
        generation: "profile".into(),
        vault_epoch: 14,
    }
}

fn scan() -> PreviousRequest {
    PreviousRequest {
        request_id: "862423d4-8efb-410a-b2a8-166def108a0b".into(),
        cancel: false,
    }
}

#[test]
fn r516_history_request_cannot_replace_an_archive_or_supply_an_approval() {
    let valid = json!({"requestId":scan().request_id,"cancel":false});
    let parsed: PreviousRequest = serde_json::from_value(valid.clone()).unwrap();
    parsed.validate("", false, false).unwrap();
    for (path, password, withdraw) in [
        ("unsafe", false, false),
        ("", true, false),
        ("", false, true),
    ] {
        assert!(parsed.validate(path, password, withdraw).is_err());
    }
    for key in [
        "path",
        "apply",
        "id",
        "scope",
        "grant",
        "confirmed",
        "review",
        "restore",
        "files",
        "password",
    ] {
        let mut bad = valid.clone();
        bad[key] = json!(true);
        assert!(serde_json::from_value::<PreviousRequest>(bad).is_err());
    }
    for key in [
        "",
        "7",
        "862423D4-8efb-410a-b2a8-166def108a0b",
        "862423d4-8efb-110a-b2a8-166def108a0b",
    ] {
        let bad = PreviousRequest {
            request_id: key.into(),
            ..scan()
        };
        assert!(bad.validate("", false, false).is_err());
    }
}

#[test]
fn r516_history_visibility_requires_original_main_writer_and_vault_epoch() {
    let checks = Checks::default();
    let pending = checks.start(&scan(), &owner(), &owner()).unwrap().unwrap();
    assert!(available(&owner(), &owner(), &pending));
    for changed in [
        Origin {
            main: false,
            ..owner()
        },
        Origin {
            unlocked: false,
            ..owner()
        },
        Origin {
            writable: false,
            ..owner()
        },
        Origin {
            vault_epoch: 15,
            ..owner()
        },
        Origin {
            instance: "other".into(),
            ..owner()
        },
        Origin {
            generation: "restored".into(),
            ..owner()
        },
    ] {
        assert!(!available(&owner(), &changed, &pending));
        assert!(checks.start(&scan(), &owner(), &changed).is_err());
    }
    let detached = Origin {
        main: false,
        ..owner()
    };
    assert!(checks.start(&scan(), &detached, &detached).is_err());
    assert!(available(&owner(), &owner(), &pending));
}

#[test]
fn r516_interrupted_inventory_and_late_cancel_do_not_control_a_new_scan() {
    let checks = Checks::default();
    let first = checks.start(&scan(), &owner(), &owner()).unwrap().unwrap();
    assert!(checks.start(&scan(), &owner(), &owner()).is_err());
    let next = PreviousRequest {
        request_id: uuid::Uuid::new_v4().to_string(),
        cancel: false,
    };
    let second = checks.start(&next, &owner(), &owner()).unwrap().unwrap();
    assert!(!available(&owner(), &owner(), &first));
    assert!(
        checks
            .start(
                &PreviousRequest {
                    cancel: true,
                    ..scan()
                },
                &owner(),
                &owner()
            )
            .unwrap()
            .is_none()
    );
    assert!(available(&owner(), &owner(), &second));
    let cancel = PreviousRequest {
        cancel: true,
        ..next
    };
    let other = Origin {
        vault_epoch: 15,
        ..owner()
    };
    assert!(checks.start(&cancel, &other, &other).unwrap().is_none());
    assert!(available(&owner(), &owner(), &second));
    assert!(checks.start(&cancel, &owner(), &owner()).unwrap().is_none());
    assert!(!available(&owner(), &owner(), &second));
}

#[test]
fn r516_archive_wire_fields_are_preserved_and_history_carries_no_authority() {
    let archive = Inspection {
        manifest: crate::backup::BackupManifest::new("unit".into(), "core".into(), false),
        agent_restore_review: Some("a".repeat(32)),
        agent_staging_recovery: None,
    };
    let previous = serde_json::to_value(&archive).unwrap();
    assert_eq!(
        serde_json::to_value(InspectReply::Archive(archive)).unwrap(),
        previous
    );
    let view = InspectReply::Previous(History {
        request_id: scan().request_id,
        scope: "agent-previous-list",
        empty: 1,
        blocked: 2,
        copies: vec![Display {
            id: uuid::Uuid::new_v4().to_string(),
            database_bytes: "1024".into(),
            files: vec!["orchestration.db"],
            change_files: vec!["orchestration.db"],
            change_directory: false,
            outer_read_shared: false,
        }],
    });
    let raw = serde_json::to_value(view).unwrap();
    assert_eq!(raw.as_object().unwrap().len(), 5);
    assert_eq!(raw["copies"][0].as_object().unwrap().len(), 6);
    assert_eq!(raw["copies"][0]["databaseBytes"], "1024");
    for key in [
        "agentRestoreReview",
        "review",
        "intent",
        "manifest",
        "path",
        "profile",
        "password",
        "vault",
    ] {
        assert!(!raw.to_string().contains(key));
    }
}
