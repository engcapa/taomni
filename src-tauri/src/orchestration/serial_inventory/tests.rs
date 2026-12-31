//! The default suite never accesses sysfs. Only the ignored hosted case
//! at the bottom may reach the production kernel metadata reader.
use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole},
    domain_auth::resolve_caller_grant_and_root,
    domain_replay,
    store::snapshot::Directory,
};
use std::cell::Cell;

fn main_user() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn command(sub: &str, command: Value) -> OrchestrationRequest {
    OrchestrationRequest {
        request_id: Uuid::new_v4().to_string(),
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        command: COMMAND.into(),
        params: json!({"generation":"g","action":ACTION,"subscriptionId":sub,"command":command}),
    }
}

fn writer() -> (tempfile::TempDir, OrchestrationService, String, u64) {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap().join("local");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let sub = owner.subscribe("main").unwrap().subscription_id;
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    (temp, owner, sub, epoch)
}

fn offer(owner: &OrchestrationService, sub: &str, epoch: u64) -> String {
    owner
        .with_owner_serial(sub, |p| {
            Ok(p.offer(epoch)["review"].as_str().unwrap().to_owned())
        })
        .unwrap()
}

fn due(owner: &OrchestrationService, sub: &str) {
    owner
        .with_owner_serial(sub, |p| {
            let Stage::Visible { last, .. } = &mut p.0.as_mut().unwrap().stage else {
                panic!("must have a visible snapshot")
            };
            *last = Instant::now() - Duration::from_secs(4);
            Ok(())
        })
        .unwrap();
}

fn inventory() -> Inventory {
    Inventory {
        names: vec!["ttyACM2".into(), "ttyUSB10".into()],
        fingerprint: [42; 32],
    }
}

fn cannot_read(_: &dyn Fn() -> bool) -> std::result::Result<Inventory, Failure> {
    panic!("stale or unapproved requests must not query an inventory")
}

#[test]
fn r1456_serial_wire_rejects_foreign_authority_extra_data_legacy_ids_and_missing_consent() {
    let (owner, sub, id) = (
        main_user(),
        format!("sub-{}", Uuid::new_v4().simple()),
        Uuid::new_v4().to_string(),
    );
    let list = json!({"type":"list","review":id,"confirmed":true,"compareWhileVisible":true});
    let params = command(&sub, list.clone()).params;
    assert!(validate(&owner, &params, "g").is_ok());
    for p in [
        AuthenticatedPrincipal::desktop_human("other", now_ms()),
        AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            role: PrincipalRole::Coordinator,
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            role: PrincipalRole::Mobile,
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            dispatch_id: Some("d".into()),
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            audience: "delegate".into(),
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            subject: "other".into(),
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            device_id: None,
            ..owner.clone()
        },
        AuthenticatedPrincipal {
            run_id: Some("r".into()),
            ..owner.clone()
        },
    ] {
        assert!(validate(&p, &params, "g").is_err());
    }
    for key in [
        "host",
        "port",
        "path",
        "arguments",
        "device",
        "baud",
        "rootDir",
        "worktreeRoot",
        "data",
        "limit",
        "names",
    ] {
        let mut changed = params.clone();
        changed[key] = json!("extra");
        assert!(validate(&owner, &changed, "g").is_err());
        let mut inner = params.clone();
        inner["command"][key] = json!("extra");
        assert!(validate(&owner, &inner, "g").is_err());
    }
    for key in ["confirmed", "compareWhileVisible"] {
        let mut bad = params.clone();
        bad["command"][key] = json!(false);
        assert!(validate(&owner, &bad, "g").is_err());
        bad["command"].as_object_mut().unwrap().remove(key);
        assert!(validate(&owner, &bad, "g").is_err());
    }
    assert!(validate(&owner, &params, "other").is_err());
    assert!(validate(&owner, &command("sub", list).params, "g").is_err());
    for name in ["write", "connect", "read", "send", "open", "configure"] {
        assert!(validate(&owner, &command(&sub, json!({"type":name})).params, "g").is_err());
    }
}

#[test]
fn r1456_serial_requires_current_internal_local_only_domain_grant_and_rejects_receipt_replay() {
    let sub = format!("sub-{}", Uuid::new_v4().simple());
    let user = main_user();
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let (mut grant, _) =
        resolve_caller_grant_and_root(&store, &user, ACTION, None, 3, false, 10).unwrap();
    let params = command(&sub, json!({"type":"review"})).params;
    let marker = admit(&store, &user, &params, &grant, 3, 12).unwrap();
    assert_eq!(marker, json!({"serialInventoryAdmitted":true}));
    assert!(admit(&store, &user, &params, &grant, 4, 12).is_err());
    grant.worktree_root = Some("repo".into());
    assert!(admit(&store, &user, &params, &grant, 3, 12).is_err());
    grant.worktree_root = None;
    grant.permitted_destinations.remove("local:desktop");
    assert!(admit(&store, &user, &params, &grant, 3, 12).is_err());
    let protected = domain_replay::protect(
        "binding",
        ACTION,
        &json!({"names":inventory().names,"review":"hidden"}),
    );
    assert_eq!(protected["result"], Value::Null);
    assert!(!protected.to_string().contains("ttyACM"));
    assert!(domain_replay::release("binding", protected).is_err());
}

#[test]
fn r1456_serial_review_and_cancellation_use_production_domain_route_without_any_inventory_read() {
    let (_temp, owner, sub, _) = writer();
    let other = owner.subscribe("other").unwrap();
    assert_eq!(other.settings["serialInventory"], false);
    let wrong = command(&other.subscription_id, json!({"type":"review"}));
    assert!(!owner.execute(&main_user(), wrong).ok);
    let req = command(&sub, json!({"type":"review"}));
    let reply = owner.execute(&main_user(), req.clone());
    if cfg!(target_os = "linux") {
        assert!(reply.ok);
        let plan = reply.result.unwrap();
        assert_eq!(plan.as_object().unwrap().len(), 8);
        assert_eq!(plan["subscriptionId"], sub);
        assert_eq!(plan["action"], ACTION);
        assert_eq!(plan["checkLimit"], 9);
        assert_eq!(plan["intervalMs"], 3000);
        assert_eq!(plan["limit"], 32);
        assert!(plan.get("names").is_none());
        assert!(!owner.execute(&main_user(), req).ok);
        let cancel = command(&sub, json!({"type":"cancel","review":plan["review"]}));
        let done = owner.execute(&main_user(), cancel);
        assert_eq!(done.result.unwrap()["cancelled"], true);
        owner
            .with_owner_serial(&sub, |p| {
                assert!(p.0.is_none());
                Ok(())
            })
            .unwrap();
    } else {
        assert!(!reply.ok);
        assert_eq!(reply.error.unwrap().code, ErrorCode::ToolUnavailable);
        assert!(!advertised(&owner, "main"));
    }
}

#[test]
fn r1456_serial_ticket_has_a_single_value_release_and_only_bounded_boolean_comparisons() {
    let (_temp, owner, sub, epoch) = writer();
    let id = offer(&owner, &sub, epoch);
    assert!(collect(&owner, &sub, &id, epoch, true, cannot_read).is_err());
    let result = collect(&owner, &sub, &id, epoch, false, |live| {
        assert!(live());
        assert!(collect(&owner, &sub, &id, epoch, false, cannot_read).is_err());
        assert!(live());
        Ok(inventory())
    })
    .unwrap();
    assert_eq!(result["names"], json!(["ttyACM2", "ttyUSB10"]));
    assert_eq!(result.as_object().unwrap().len(), 3);
    assert!(collect(&owner, &sub, &id, epoch, false, cannot_read).is_err());
    // Pin the comparison clock to avoid making the early-request test
    // depend on how quickly a busy test runner schedules the next call.
    owner
        .with_owner_serial(&sub, |p| {
            let Stage::Visible { last, .. } = &mut p.0.as_mut().unwrap().stage else {
                panic!("expected a published registration")
            };
            *last = Instant::now() + Duration::from_secs(60);
            Ok(())
        })
        .unwrap();
    assert!(collect(&owner, &sub, &id, epoch, true, cannot_read).is_err());
    for left in (0..CHECKS).rev() {
        due(&owner, &sub);
        let reply = collect(&owner, &sub, &id, epoch, true, |_| Ok(inventory())).unwrap();
        assert_eq!(
            reply,
            json!({"review":id,"expiresAtMs":result["expiresAtMs"],"current":true,"checksLeft":left})
        );
    }
    due(&owner, &sub);
    assert!(collect(&owner, &sub, &id, epoch, true, cannot_read).is_err());
}

#[test]
fn r1456_serial_lost_original_subscription_and_even_same_epoch_replacement_cannot_finish() {
    let (_temp, owner, sub, epoch) = writer();
    let id = offer(&owner, &sub, epoch);
    let new = owner.subscribe("main").unwrap().subscription_id;
    assert!(collect(&owner, &new, &id, epoch, false, cannot_read).is_err());
    assert!(
        collect(&owner, &sub, &id, epoch, false, |live| {
            assert!(live());
            assert!(owner.unsubscribe_window(&sub, "main"));
            assert!(!live());
            Ok(inventory())
        })
        .is_err()
    );
    assert!(collect(&owner, &new, &id, epoch, false, cannot_read).is_err());
    let token = offer(&owner, &new, epoch);
    assert!(
        collect(&owner, &new, &token, epoch, false, |live| {
            assert!(owner.unsubscribe(&new));
            assert!(!live());
            Ok(inventory())
        })
        .is_err()
    );
}

#[test]
fn r1456_serial_replacement_or_cancel_during_collection_never_reuses_or_removes_another_plan() {
    let (_temp, owner, sub, epoch) = writer();
    let old = offer(&owner, &sub, epoch);
    let mut next = String::new();
    assert!(
        collect(&owner, &sub, &old, epoch, false, |live| {
            next = offer(&owner, &sub, epoch);
            assert!(!live());
            Ok(inventory())
        })
        .is_err()
    );
    assert!(collect(&owner, &sub, &old, epoch, false, cannot_read).is_err());
    assert!(
        collect(&owner, &sub, &next, epoch, false, |live| {
            assert!(live());
            owner
                .with_owner_serial(&sub, |p| {
                    p.cancel(&next, epoch);
                    Ok(())
                })
                .unwrap();
            assert!(!live());
            Ok(inventory())
        })
        .is_err()
    );
    assert!(collect(&owner, &sub, &next, epoch, false, cannot_read).is_err());
}

#[test]
fn r1456_serial_expiration_or_vault_lock_invalidates_the_read_and_a_new_epoch_cannot_replay() {
    let (_temp, owner, sub, epoch) = writer();
    let old = offer(&owner, &sub, epoch);
    owner
        .with_owner_serial(&sub, |p| {
            p.0.as_mut().unwrap().until = Instant::now();
            Ok(())
        })
        .unwrap();
    assert!(collect(&owner, &sub, &old, epoch, false, cannot_read).is_err());
    let active = offer(&owner, &sub, epoch);
    assert!(
        collect(&owner, &sub, &active, epoch, false, |live| {
            owner.on_vault_locked(now_ms()).unwrap();
            assert!(!live());
            Ok(inventory())
        })
        .is_err()
    );
    assert!(!advertised(&owner, "main"));
    owner.on_vault_unlocked();
    let new_epoch = owner.capture_request_epoch(COMMAND).unwrap();
    assert_ne!(new_epoch, epoch);
    assert!(collect(&owner, &sub, &active, new_epoch, false, cannot_read).is_err());
}

#[test]
fn r1456_serial_changed_witness_or_changed_audit_rejects_the_whole_display_and_all_retries() {
    let (_temp, owner, sub, epoch) = writer();
    for change_audit in [false, true] {
        let id = offer(&owner, &sub, epoch);
        let mut first = inventory();
        first.names.clear();
        let reply = collect(&owner, &sub, &id, epoch, false, |_| Ok(first)).unwrap();
        assert_eq!(reply["names"], json!([]));
        due(&owner, &sub);
        let changed = collect(&owner, &sub, &id, epoch, true, |live| {
            assert!(live());
            if change_audit {
                owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE policy=?1",
                        [POLICY],
                    )
                    .unwrap();
            }
            Ok(Inventory {
                names: vec![],
                fingerprint: [if change_audit { 42 } else { 43 }; 32],
            })
        });
        assert!(changed.is_err());
        assert!(collect(&owner, &sub, &id, epoch, true, cannot_read).is_err());
    }
}

#[test]
fn r1456_serial_audit_contains_only_the_bounded_authorization_and_failure_is_never_an_empty_list() {
    let (_temp, owner, sub, epoch) = writer();
    let attempts = Cell::new(0);
    for error in [
        Failure::Unavailable,
        Failure::Changed,
        Failure::Limit,
        Failure::Revoked,
    ] {
        let id = offer(&owner, &sub, epoch);
        let r = collect(&owner, &sub, &id, epoch, false, |_| {
            attempts.set(attempts.get() + 1);
            Err(error)
        });
        assert!(r.is_err());
        assert!(collect(&owner, &sub, &id, epoch, false, cannot_read).is_err());
    }
    assert_eq!(attempts.get(), 4);
    let store = owner.store_guard().unwrap();
    let n:i64=store.conn.query_row(
        "SELECT COUNT(*) FROM audit_log WHERE policy=?1 AND actor='desktop:main' AND decision='authorized' AND result=?2",
        rusqlite::params![POLICY,json!({"action":"serial.list","desktopOnly":true,"checkLimit":9,"readDevice":false}).to_string()],|row|row.get(0)).unwrap();
    assert_eq!(n, 4);
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Opt-in hosted Linux runner with declared disposable USB tty registrations only"]
fn orchestration_native_owner_serial_matches_the_isolated_kernel_fixture_without_opening_devices() {
    let expected: Vec<String> =
        serde_json::from_str(&std::env::var("TAOMNI_QA_SERIAL_NAMES").unwrap()).unwrap();
    assert!(!expected.is_empty() && expected.len() <= LIMIT);
    let (_tmp, owner, sub, _) = writer();
    let run = |cmd| owner.execute(&main_user(), command(&sub, cmd));
    let plan = run(json!({"type":"review"})).result.unwrap();
    let id = &plan["review"];
    let get = json!({"type":"list","review":id,"confirmed":true,"compareWhileVisible":true});
    let result = run(get.clone()).result.unwrap();
    assert!(result["names"] == json!(expected));
    assert!(!run(get).ok);
    std::thread::sleep(Duration::from_millis(3100));
    let check = run(json!({"type":"check","review":id})).result.unwrap();
    assert_eq!(check["current"], true);
    assert!(check.get("names").is_none());
    let close = run(json!({"type":"cancel","review":id}));
    assert_eq!(close.result.unwrap()["cancelled"], true);
    assert!(!run(json!({"type":"check","review":id})).ok);
}
