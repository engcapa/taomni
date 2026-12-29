use super::super::{
    contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole},
    domain_auth::resolve_caller_grant_and_root,
    domain_replay,
    store::snapshot::Directory,
};
use super::*;
use std::cell::Cell;

fn encode(name: &str) -> Vec<u8> {
    name.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn index(rows: &[&str]) -> names::Index {
    names::Index {
        revision: 12,
        entries: rows
            .iter()
            .enumerate()
            .map(|(i, name)| (Uuid::from_u128(i as u128 + 1), (91, name.to_string())))
            .collect(),
    }
}

#[test]
fn r296_wsl_validates_only_bounded_terminated_names_and_guid_registration_keys() {
    for name in ["Ubuntu-24.04", "Debian", "内测 2", "docker-desktop", "a_b"] {
        assert_eq!(names::decode(&encode(name)).unwrap(), name);
    }
    for name in [
        "",
        " name",
        "test.",
        "../other",
        "test\0more",
        "foo:bar",
        "name\\bin",
        "console\n123",
        "a\u{202e}b",
        "-run",
        "ghp_abcdefghijklmnop",
        &"x".repeat(129),
    ] {
        assert!(names::decode(&encode(name)).is_err(), "{name}");
    }
    for bytes in [&[0u8, 0xd8, 0, 0][..], &[97, 0, 98, 0], &[97, 0, 0]] {
        assert!(names::decode(bytes).is_err());
    }
    let id = Uuid::new_v4();
    assert_eq!(names::key(&id.braced().to_string()).unwrap(), id);
    assert!(names::key(&id.to_string()).is_err());
    assert!(names::key(&Uuid::nil().braced().to_string()).is_err());
    assert!(names::key("unknown\\branch").is_err());
}

#[test]
fn r296_wsl_requires_confirmed_registration_and_two_identical_observations() {
    let check = || Ok(());
    let fresh = || Ok(index(&["Ubuntu", "Alpine"]));
    let all = names::collect(&check, fresh, |_| Ok(true)).unwrap();
    assert_eq!(all, ["Alpine", "Ubuntu"]);
    assert!(names::collect(&check, fresh, |s| Ok(s != "Ubuntu")).is_err());
    assert!(names::collect(&check, || Ok(index(&["Alpine", "alpine"])), |_| Ok(true)).is_err());
    assert!(names::collect(&check, || Ok(index(&["X"; 65])), |_| Ok(true)).is_err());
    for change in 0..3 {
        let mut n = 0;
        assert!(
            names::collect(
                &check,
                || {
                    let mut state = fresh()?;
                    n += 1;
                    if n == 2 {
                        match change {
                            0 => state.revision += 1,
                            1 => state.entries.values_mut().next().unwrap().0 += 1,
                            _ => state.entries.values_mut().next().unwrap().1 = "Other".into(),
                        }
                    }
                    Ok(state)
                },
                |_| Ok(true)
            )
            .is_err()
        );
    }
    let count = Cell::new(0);
    assert!(
        names::collect(
            &|| if count.get() > 0 {
                Err(denied())
            } else {
                Ok(())
            },
            fresh,
            |_| {
                count.set(count.get() + 1);
                Ok(true)
            }
        )
        .is_err()
    );
    assert_eq!(count.get(), 1);
}

fn main_user() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}
fn request(command: Value) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: Uuid::new_v4().to_string(),
        command: COMMAND.into(),
        params: json!({"action":ACTION,"generation":"g","command":command}),
    }
}
fn writer() -> (tempfile::TempDir, OrchestrationService) {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap().join("local");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    (temp, owner)
}

#[test]
fn r296_wsl_scope_rejects_forged_authority_mixed_roots_and_stale_generations() {
    let owner = main_user();
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let (mut grant, _) =
        resolve_caller_grant_and_root(&store, &owner, ACTION, None, 3, false, 10).unwrap();
    let params = request(json!({"type":"review"})).params;
    assert_eq!(
        admit(&store, &owner, &params, &grant, 3, 12).unwrap(),
        json!({"wslInventoryAdmitted":true})
    );
    assert!(admit(&store, &owner, &params, &grant, 4, 12).is_err());
    grant.worktree_root = Some("workspace".into());
    assert!(admit(&store, &owner, &params, &grant, 3, 12).is_err());
    let mut forged = params.clone();
    forged["repoRoot"] = json!("arbitrary");
    assert!(validate(&owner, &forged, "g").is_err());
    assert!(validate(&owner, &params, "new").is_err());
    for command in [
        json!({"type":"review","program":"tool"}),
        json!({"type":"launch"}),
        json!({"type":"list","review":"bad","confirmed":true}),
        json!({"type":"list","review":Uuid::new_v4().to_string(),"confirmed":false}),
        json!({"type":"cancel","review":"bad"}),
    ] {
        assert!(validate(&owner, &request(command).params, "g").is_err());
    }
    let mut worker = owner.clone();
    worker.role = PrincipalRole::Worker;
    assert!(validate(&worker, &params, "g").is_err());
    let mut attached = owner.clone();
    attached.dispatch_id = Some("dispatch".into());
    assert!(validate(&attached, &params, "g").is_err());
    assert!(
        validate(
            &AuthenticatedPrincipal::desktop_human("other", now_ms()),
            &params,
            "g"
        )
        .is_err()
    );
}

#[test]
fn r296_wsl_read_is_one_use_and_cannot_restore_or_replay_names() {
    let (_temp, owner) = writer();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let manager = &owner.wsl_inventory;
    let previous = manager.offer(epoch).unwrap();
    let current = manager.offer(epoch).unwrap();
    assert!(previous.check(&owner).is_err());
    manager.cancel(&previous.id, epoch);
    assert!(manager.claim(&current.id, epoch + 1).is_err());
    let result = manager
        .collect(&owner, &current.id, epoch, |check| {
            check()?;
            assert!(owner.try_store_guard().is_ok());
            assert!(manager.claim(&current.id, epoch).is_err());
            Ok(vec!["Local-Demo".into()])
        })
        .unwrap();
    assert_eq!(result["distributions"], json!(["Local-Demo"]));
    assert!(manager.claim(&current.id, epoch).is_err());
    let protected = domain_replay::protect("binding", ACTION, &result);
    assert!(!protected.to_string().contains("Local-Demo"));
    assert!(domain_replay::release("binding", protected).is_err());
    let ticket = manager.offer(epoch).unwrap();
    assert!(
        manager
            .collect(&owner, &ticket.id, epoch, |_| Err(unavailable()))
            .is_err()
    );
    assert!(manager.claim(&ticket.id, epoch).is_err());
}

#[test]
fn r296_wsl_cancellation_or_vault_transition_during_discovery_blocks_publication() {
    let (_temp, owner) = writer();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let manager = &owner.wsl_inventory;
    for revoke in [false, true] {
        let current = manager.offer(epoch).unwrap();
        let result = manager.collect(&owner, &current.id, epoch, |check| {
            check()?;
            if revoke {
                owner.on_vault_locked(now_ms())?;
            } else {
                manager.cancel(&current.id, epoch);
            }
            assert!(check().is_err());
            Ok(vec!["private".into()])
        });
        assert!(result.is_err());
        assert!(manager.claim(&current.id, epoch).is_err());
    }
    assert!(
        !owner
            .execute(&main_user(), request(json!({"type":"review"})))
            .ok
    );
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
#[test]
fn r296_wsl_unsupported_hosts_do_not_advertise_or_fake_an_empty_listing() {
    let (_temp, owner) = writer();
    assert_eq!(
        owner.subscribe("main").unwrap().settings["wslInventory"],
        false
    );
    let req = request(json!({"type":"review"}));
    let result = owner.execute(&main_user(), req.clone());
    assert!(!result.ok);
    assert_eq!(result.error.unwrap().code, ErrorCode::ToolUnavailable);
    assert!(result.result.is_none());
    assert_eq!(
        owner.execute(&main_user(), req).error.unwrap().code,
        ErrorCode::Conflict
    );
    assert!(owner.wsl_inventory.slot.lock().unwrap().is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
#[ignore = "Requires a disposable Windows account with a real registered WSL image"]
fn native_windows_wsl_distributions_match_the_preinstalled_fixture_and_are_never_replayed() {
    let expected: Vec<String> =
        serde_json::from_str(&std::env::var("TAOMNI_QA_WSL_EXPECTED").unwrap()).unwrap();
    assert!(!expected.is_empty());
    let (_temp, owner) = writer();
    assert_eq!(
        owner.subscribe("main").unwrap().settings["wslInventory"],
        true
    );
    assert_eq!(
        owner.subscribe("other").unwrap().settings["wslInventory"],
        false
    );
    let offer = || {
        owner
            .execute(&main_user(), request(json!({"type":"review"})))
            .result
            .unwrap()
    };
    let preview = offer();
    let run = request(json!({"type":"list","review":preview["review"],"confirmed":true}));
    let reply = owner.execute(&main_user(), run.clone());
    assert_eq!(reply.result.unwrap()["distributions"], json!(expected));
    assert!(!owner.execute(&main_user(), run).ok);
    let again = offer();
    let stop = request(json!({"type":"cancel","review":again["review"]}));
    assert!(owner.execute(&main_user(), stop).ok);
    assert!(
        !owner
            .execute(
                &main_user(),
                request(json!({"type":"list","review":again["review"],"confirmed":true}))
            )
            .ok
    );
}
