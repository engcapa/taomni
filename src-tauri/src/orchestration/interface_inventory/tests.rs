//! All normal tests use generated counters. Only the final opt-in hosted
//! check reaches the Linux registration reader, after a declared fixture.
use super::*;
use crate::{
    nettools::Counts,
    orchestration::{
        contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole},
        domain_auth::resolve_caller_grant_and_root,
        domain_replay, serial_inventory,
        store::snapshot::Directory,
    },
};

fn actor() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn request(sub: &str, command: Value) -> OrchestrationRequest {
    OrchestrationRequest {
        request_id: Uuid::new_v4().to_string(),
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        command: COMMAND.into(),
        params: json!({"generation":"g","subscriptionId":sub,"action":ACTION,"command":command}),
    }
}

fn setup() -> (tempfile::TempDir, OrchestrationService, String, u64) {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap().join("local");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let sub = owner.subscribe("main").unwrap().subscription_id;
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    (temp, owner, sub, epoch)
}

fn offered(owner: &OrchestrationService, sub: &str, epoch: u64) -> String {
    owner
        .with_owner_interface(sub, |p| {
            Ok(p.offer(epoch)["review"].as_str().unwrap().to_owned())
        })
        .unwrap()
}

fn timer(owner: &OrchestrationService, sub: &str, due: bool) {
    owner
        .with_owner_interface(sub, |p| {
            let Stage::Visible { last, .. } = &mut p.0.as_mut().unwrap().stage else {
                panic!("no aggregate")
            };
            *last = if due {
                Instant::now() - Duration::from_secs(4)
            } else {
                Instant::now() + Duration::from_secs(60)
            };
            Ok(())
        })
        .unwrap();
}

fn sample() -> Inventory {
    Inventory {
        counts: Counts {
            enabled: 4,
            disabled: 2,
            up: 2,
            lower_layer_down: 1,
            unknown: 1,
            ..Counts::default()
        },
        fingerprint: [9; 32],
    }
}
fn forbidden(_: &dyn Fn() -> bool) -> Observation<Inventory> {
    panic!("unapproved read")
}

#[test]
fn r1466_interface_only_accepts_owner_summary_not_targets_scans_actions_or_serial_consent() {
    let sub = format!("sub-{}", Uuid::new_v4().simple());
    let id = Uuid::new_v4().to_string();
    let params = request(
        &sub,
        json!({"type":"summarize","confirmed":true,"compareWhileVisible":true,"review":id}),
    )
    .params;
    assert!(validate(&actor(), &params, "g").is_ok());
    assert!(validate(&actor(), &params, "other").is_err());
    for user in [
        AuthenticatedPrincipal::desktop_human("other", now_ms()),
        AuthenticatedPrincipal {
            role: PrincipalRole::Mobile,
            ..actor()
        },
        AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            ..actor()
        },
        AuthenticatedPrincipal {
            role: PrincipalRole::Coordinator,
            ..actor()
        },
        AuthenticatedPrincipal {
            role: PrincipalRole::ExternalMcp,
            ..actor()
        },
        AuthenticatedPrincipal {
            audience: "delegate".into(),
            ..actor()
        },
        AuthenticatedPrincipal {
            device_id: None,
            ..actor()
        },
        AuthenticatedPrincipal {
            dispatch_id: Some("d".into()),
            ..actor()
        },
        AuthenticatedPrincipal {
            run_id: Some("r".into()),
            ..actor()
        },
    ] {
        assert!(validate(&user, &params, "g").is_err());
    }
    for key in [
        "endpoint",
        "address",
        "interface",
        "name",
        "path",
        "index",
        "flags",
        "commands",
        "hosts",
        "remote",
        "names",
        "source",
        "worktreeRoot",
    ] {
        let mut changed = params.clone();
        changed[key] = json!("extra");
        assert!(validate(&actor(), &changed, "g").is_err());
        let mut changed = params.clone();
        changed["command"][key] = json!("extra");
        assert!(validate(&actor(), &changed, "g").is_err());
    }
    for key in ["confirmed", "compareWhileVisible"] {
        let mut changed = params.clone();
        changed["command"][key] = json!(false);
        assert!(validate(&actor(), &changed, "g").is_err());
        changed["command"].as_object_mut().unwrap().remove(key);
        assert!(validate(&actor(), &changed, "g").is_err());
    }
    for op in [
        "list", "lookup", "resolve", "probe", "connect", "send", "scan", "ping", "set",
    ] {
        let mut changed = params.clone();
        changed["command"]["type"] = json!(op);
        assert!(validate(&actor(), &changed, "g").is_err());
    }
    let mut wrong = params;
    wrong["action"] = json!(serial_inventory::ACTION);
    assert!(validate(&actor(), &wrong, "g").is_err());
    assert!(owner_inventory::validate::<crate::serial::Inventory>(&actor(), &wrong, "g").is_err());
}

#[test]
fn r1466_interface_requires_original_local_domain_authority_and_never_replays_counts() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let sub = format!("sub-{}", Uuid::new_v4().simple());
    let user = actor();
    let params = request(&sub, json!({"type":"review"})).params;
    let (grant, _) =
        resolve_caller_grant_and_root(&store, &user, ACTION, None, 3, false, 10).unwrap();
    let try_grant = |g: &GrantScope| admit(&store, &user, &params, g, 3, 12);
    assert_eq!(
        try_grant(&grant).unwrap(),
        json!({"interfaceSummaryAdmitted":true})
    );
    assert!(admit(&store, &user, &params, &grant, 4, 12).is_err());
    let mut changed = grant.clone();
    changed.actions.remove(ACTION);
    assert!(try_grant(&changed).is_err());
    let mut changed = grant.clone();
    changed.worktree_root = Some("repo".into());
    assert!(try_grant(&changed).is_err());
    let mut changed = grant.clone();
    changed.permitted_destinations.remove("local:desktop");
    assert!(try_grant(&changed).is_err());
    let protected = domain_replay::protect(
        "key",
        ACTION,
        &json!({"counts":sample().counts,"review":"private"}),
    );
    assert!(protected["result"].is_null());
    assert!(!protected.to_string().contains("enabled"));
    assert!(domain_replay::release("key", protected).is_err());
}

#[test]
fn r1466_interface_review_and_cancellation_reach_the_main_service_without_enumeration() {
    let (_temp, owner, sub, epoch) = setup();
    let other = owner.subscribe("other").unwrap();
    assert_eq!(other.settings["interfaceSummary"], false);
    assert_eq!(other.settings["serialInventory"], false);
    assert!(
        !owner
            .execute(
                &actor(),
                request(&other.subscription_id, json!({"type":"review"}))
            )
            .ok
    );
    let req = request(&sub, json!({"type":"review"}));
    assert!(
        finish(
            &owner,
            &actor(),
            &req,
            epoch,
            &json!({"serialInventoryAdmitted":true})
        )
        .is_err()
    );
    let response = owner.execute(&actor(), req.clone());
    if cfg!(target_os = "linux") {
        assert!(response.ok);
        let plan = response.result.unwrap();
        assert_eq!(plan.as_object().unwrap().len(), 8);
        assert_eq!(plan["action"], ACTION);
        assert_eq!(plan["limit"], 64);
        assert_eq!(plan["subscriptionId"], sub);
        assert_eq!(plan["intervalMs"], 3000);
        assert_eq!(plan["checkLimit"], 9);
        assert!(plan.get("counts").is_none());
        assert!(!owner.execute(&actor(), req).ok);
        let close = owner.execute(
            &actor(),
            request(&sub, json!({"type":"cancel","review":plan["review"]})),
        );
        assert_eq!(close.result.unwrap()["cancelled"], true);
        owner
            .with_owner_interface(&sub, |p| {
                assert!(p.0.is_none());
                Ok(())
            })
            .unwrap();
    } else {
        assert!(!advertised(&owner, "main"));
        assert_eq!(response.error.unwrap().code, ErrorCode::ToolUnavailable);
    }
}

#[test]
fn r1466_interface_aggregate_and_serial_names_have_disjoint_approvals_and_cancellation() {
    let (_temp, owner, sub, epoch) = setup();
    let id = offered(&owner, &sub, epoch);
    let serial = owner
        .with_owner_serial(&sub, |p| Ok(p.offer(epoch)))
        .unwrap();
    assert_eq!(serial["limit"], 32);
    let old = serial["review"].as_str().unwrap();
    assert!(collect(&owner, &sub, old, epoch, false, forbidden).is_err());
    assert!(
        owner_inventory::collect::<crate::serial::Inventory>(
            &owner,
            &sub,
            &id,
            epoch,
            false,
            |_| panic!("aggregate must never approve a port list")
        )
        .is_err()
    );
    owner
        .with_owner_serial(&sub, |p| {
            p.cancel(&id, epoch);
            Ok(())
        })
        .unwrap();
    owner
        .with_owner_interface(&sub, |p| {
            p.cancel(old, epoch);
            Ok(())
        })
        .unwrap();
    let aggregate = collect(&owner, &sub, &id, epoch, false, |_| Ok(sample())).unwrap();
    assert!(aggregate.get("names").is_none());
    let actual = owner_inventory::collect(&owner, &sub, old, epoch, false, |_| {
        Ok(crate::serial::Inventory {
            names: vec!["ttyUSB1".into()],
            fingerprint: [9; 32],
        })
    })
    .unwrap();
    assert_eq!(actual["names"], json!(["ttyUSB1"]));
    assert!(actual.get("counts").is_none());
    assert_eq!(actual.as_object().unwrap().len(), 3);
}

#[test]
fn r1466_interface_consent_allows_one_snapshot_and_only_nine_bounded_comparisons() {
    let (_temp, owner, sub, epoch) = setup();
    let id = offered(&owner, &sub, epoch);
    assert!(collect(&owner, &sub, &id, epoch, true, forbidden).is_err());
    let released = collect(&owner, &sub, &id, epoch, false, |live| {
        assert!(live());
        assert!(collect(&owner, &sub, &id, epoch, false, forbidden).is_err());
        assert!(live());
        Ok(sample())
    })
    .unwrap();
    assert_eq!(released["counts"], json!(sample().counts));
    assert_eq!(released.as_object().unwrap().len(), 3);
    assert!(collect(&owner, &sub, &id, epoch, false, forbidden).is_err());
    timer(&owner, &sub, false);
    assert!(collect(&owner, &sub, &id, epoch, true, forbidden).is_err());
    for remaining in (0..CHECKS).rev() {
        timer(&owner, &sub, true);
        let reply = collect(&owner, &sub, &id, epoch, true, |_| Ok(sample())).unwrap();
        assert_eq!(
            reply,
            json!({"review":id,"current":true,"checksLeft":remaining,"expiresAtMs":released["expiresAtMs"]})
        );
    }
    timer(&owner, &sub, true);
    assert!(collect(&owner, &sub, &id, epoch, true, forbidden).is_err());
}

#[test]
fn r1466_interface_expiry_original_subscription_and_vault_transitions_fence_late_publication() {
    let (_temp, owner, sub, epoch) = setup();
    let id = offered(&owner, &sub, epoch);
    let next = owner.subscribe("main").unwrap().subscription_id;
    assert!(collect(&owner, &next, &id, epoch, false, forbidden).is_err());
    assert!(
        collect(&owner, &sub, &id, epoch, false, |live| {
            assert!(live());
            assert!(owner.unsubscribe_window(&sub, "main"));
            assert!(!live());
            Ok(sample())
        })
        .is_err()
    );
    let expired = offered(&owner, &next, epoch);
    owner
        .with_owner_interface(&next, |p| {
            p.0.as_mut().unwrap().until = Instant::now();
            Ok(())
        })
        .unwrap();
    assert!(collect(&owner, &next, &expired, epoch, false, forbidden).is_err());
    let active = offered(&owner, &next, epoch);
    assert!(
        collect(&owner, &next, &active, epoch, false, |live| {
            owner.on_vault_locked(now_ms()).unwrap();
            assert!(!live());
            Ok(sample())
        })
        .is_err()
    );
    assert!(!advertised(&owner, "main"));
    owner.on_vault_unlocked();
    let new = owner.capture_request_epoch(COMMAND).unwrap();
    assert_ne!(new, epoch);
    assert!(collect(&owner, &next, &active, new, false, forbidden).is_err());
}

#[test]
fn r1466_interface_new_decision_or_cancellation_never_transfers_a_running_read() {
    let (_temp, owner, sub, epoch) = setup();
    let id = offered(&owner, &sub, epoch);
    let mut newer = String::new();
    assert!(
        collect(&owner, &sub, &id, epoch, false, |live| {
            newer = offered(&owner, &sub, epoch);
            assert!(!live());
            Ok(sample())
        })
        .is_err()
    );
    assert!(collect(&owner, &sub, &id, epoch, false, forbidden).is_err());
    assert!(
        collect(&owner, &sub, &newer, epoch, false, |live| {
            assert!(live());
            owner
                .with_owner_interface(&sub, |p| {
                    p.cancel(&newer, epoch);
                    Ok(())
                })
                .unwrap();
            assert!(!live());
            Ok(sample())
        })
        .is_err()
    );
    assert!(collect(&owner, &sub, &newer, epoch, false, forbidden).is_err());
}

#[test]
fn r1466_interface_same_counts_with_new_source_or_a_changed_consent_block_all_rechecks() {
    let (_temp, owner, sub, epoch) = setup();
    for audit in [false, true] {
        let id = offered(&owner, &sub, epoch);
        collect(&owner, &sub, &id, epoch, false, |_| Ok(sample())).unwrap();
        timer(&owner, &sub, true);
        let checked = collect(&owner, &sub, &id, epoch, true, |live| {
            assert!(live());
            let mut changed = sample();
            if audit {
                owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE policy=?1",
                        [POLICY],
                    )
                    .unwrap();
            } else {
                changed.fingerprint[0] ^= 1;
            }
            Ok(changed)
        });
        assert!(checked.is_err());
        assert!(collect(&owner, &sub, &id, epoch, true, forbidden).is_err());
    }
}

#[test]
fn r1466_interface_inconsistent_totals_partial_failure_and_overflow_leave_only_consent() {
    let (_temp, owner, sub, epoch) = setup();
    for broken in [
        Some(Failure::Unavailable),
        Some(Failure::Limit),
        Some(Failure::Changed),
        Some(Failure::Revoked),
        None,
    ] {
        let id = offered(&owner, &sub, epoch);
        assert!(
            collect(&owner, &sub, &id, epoch, false, |_| {
                if let Some(e) = broken {
                    return Err(e);
                }
                let mut invalid = sample();
                invalid.counts.disabled = 255;
                Ok(invalid)
            })
            .is_err()
        );
        assert!(collect(&owner, &sub, &id, epoch, false, forbidden).is_err());
    }
    let store = owner.store_guard().unwrap();
    let (n,valid):(i64,i64)=store.conn.query_row(
        "SELECT COUNT(*),SUM(result=?2) FROM audit_log WHERE policy=?1",
        rusqlite::params![POLICY,json!({"action":ACTION,"desktopOnly":true,"checkLimit":9,"aggregateOnly":true,"activeProbe":false}).to_string()],
        |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!((n, valid), (5, 5));
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
}

#[cfg(target_os = "linux")]
mod hosted;
