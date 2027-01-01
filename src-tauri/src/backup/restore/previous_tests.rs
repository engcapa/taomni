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
        lookup: Lookup::Previous,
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
        lookup: Lookup::Previous,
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
        review_id: "b".repeat(64),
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

#[test]
fn r546_restore_parent_history_is_an_explicit_metadata_mode_without_input_authority() {
    let old = scan();
    let mut raw = json!({"requestId":old.request_id,"cancel":false});
    let earlier: PreviousRequest = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(earlier.lookup, Lookup::Previous);
    raw["lookup"] = json!("restoreParents");
    let selected: PreviousRequest = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(selected.lookup, Lookup::RestoreParents);
    selected.validate("", false, false).unwrap();
    for (path, password, withdraw) in [
        ("restore", false, false),
        ("", true, false),
        ("", false, true),
    ] {
        assert!(selected.validate(path, password, withdraw).is_err());
    }
    for key in [
        "scope",
        "id",
        "action",
        "confirm",
        "review",
        "path",
        "verifiedAgentRotation",
        "numbered",
        "files",
    ] {
        let mut invalid = raw.clone();
        invalid[key] = json!(true);
        assert!(
            serde_json::from_value::<PreviousRequest>(invalid).is_err(),
            "{key}"
        );
    }
    for wrong in [
        serde_json::Value::Null,
        json!(true),
        json!("previous"),
        json!("latest"),
        json!("restoreParent"),
    ] {
        let mut invalid = raw.clone();
        invalid["lookup"] = wrong;
        assert!(serde_json::from_value::<PreviousRequest>(invalid).is_err());
    }
}

#[test]
fn r546_restore_parent_withdrawal_cannot_cancel_a_previous_generation_check() {
    let checks = Checks::default();
    let parent = PreviousRequest {
        lookup: Lookup::RestoreParents,
        ..scan()
    };
    let previous = checks.start(&scan(), &owner(), &owner()).unwrap().unwrap();
    assert!(checks.start(&parent, &owner(), &owner()).is_err());
    let stop = PreviousRequest {
        cancel: true,
        ..parent
    };
    assert!(checks.start(&stop, &owner(), &owner()).unwrap().is_none());
    assert!(available(&owner(), &owner(), &previous));
    let next = PreviousRequest {
        lookup: Lookup::RestoreParents,
        request_id: uuid::Uuid::new_v4().to_string(),
        cancel: false,
    };
    let pending = checks.start(&next, &owner(), &owner()).unwrap().unwrap();
    assert!(!available(&owner(), &owner(), &previous));
    assert!(checks.start(&stop, &owner(), &owner()).unwrap().is_none());
    let wrong = PreviousRequest {
        lookup: Lookup::Previous,
        request_id: next.request_id.clone(),
        cancel: true,
    };
    assert!(checks.start(&wrong, &owner(), &owner()).unwrap().is_none());
    assert!(available(&owner(), &owner(), &pending));
    let cancel = PreviousRequest {
        cancel: true,
        ..next
    };
    assert!(checks.start(&cancel, &owner(), &owner()).unwrap().is_none());
    assert!(!available(&owner(), &owner(), &pending));
}

#[test]
fn r546_parent_visibility_expires_with_the_original_main_owner_and_vault() {
    let checks = Checks::default();
    let request = PreviousRequest {
        lookup: Lookup::RestoreParents,
        ..scan()
    };
    let pending = checks.start(&request, &owner(), &owner()).unwrap().unwrap();
    for changed in [
        Origin {
            main: false,
            ..owner()
        },
        Origin {
            writable: false,
            ..owner()
        },
        Origin {
            unlocked: false,
            ..owner()
        },
        Origin {
            generation: "changed".into(),
            ..owner()
        },
        Origin {
            instance: "replacement".into(),
            ..owner()
        },
        Origin {
            vault_epoch: 22,
            ..owner()
        },
    ] {
        assert!(!available(&owner(), &changed, &pending));
        assert!(checks.start(&request, &owner(), &changed).is_err());
    }
    let other = Origin {
        vault_epoch: 22,
        ..owner()
    };
    let withdrawn = PreviousRequest {
        cancel: true,
        ..request
    };
    assert!(checks.start(&withdrawn, &other, &other).unwrap().is_none());
    assert!(available(&owner(), &owner(), &pending));
}

#[test]
fn r546_restore_parent_report_has_no_ordinal_paths_proofs_or_rollback_authority() {
    let request_id = scan().request_id;
    let report = InspectReply::Parents(ParentHistory {
        scope: "agent-restore-parent-list",
        request_id: request_id.clone(),
        needs_previous: 1,
        blocked: 2,
        empty: 1,
        backups_read_shared: false,
        parents: vec![ParentDisplay {
            id: uuid::Uuid::new_v4().to_string(),
            files: vec!["orchestration.db"],
            database_bytes: "8192".into(),
            numbered_files: 2,
            numbered_bytes: "101010".into(),
            change_directory: true,
        }],
    });
    let parsed = serde_json::to_value(report).unwrap();
    assert_eq!(parsed.as_object().unwrap().len(), 7);
    assert_eq!(parsed["requestId"], request_id);
    assert_eq!(parsed["scope"], "agent-restore-parent-list");
    let entry = &parsed["parents"][0];
    assert_eq!(entry.as_object().unwrap().len(), 6);
    assert_eq!(entry["numberedBytes"], "101010");
    assert_eq!(entry["numberedFiles"], 2);
    assert_eq!(entry["changeDirectory"], true);
    for name in [
        "path",
        "ordinal",
        "review",
        "proof",
        "sid",
        "acl",
        "approved",
        "manifest",
        "intent",
        "password",
        "filesChanged",
    ] {
        assert!(
            parsed.get(name).is_none() && entry.get(name).is_none(),
            "{name}"
        );
    }
}
