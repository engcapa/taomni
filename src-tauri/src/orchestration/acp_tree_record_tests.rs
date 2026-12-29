use super::*;
use crate::orchestration::acp_activity::AcpTreeSummary;

fn profile() -> AcpTreeSummary {
    let counts = |n| AcpActivity {
        terminals: n,
        tool_calls: n,
        subagents: n,
        other: 0,
        reported: true,
    };
    AcpTreeSummary {
        version: 1,
        levels: 2,
        root: counts(1),
        total: counts(2),
        closed: None,
    }
}

fn setup(s: &mut OrchestrationStore, enabled: bool) -> Binding {
    let mut data = serde_json::to_value(pin()).unwrap();
    data["backgroundResume"] = json!(true);
    if enabled {
        data["backgroundTreeResume"] = json!(true);
    }
    let mut b = seed(s, serde_json::from_value(data).unwrap(), 100).unwrap();
    started(s, &b, 101);
    let c = &b.claim;
    s.record_reservation_turn_link(&c.dispatch_id, "turn-1", Some("acp-3"), None, 101)
        .unwrap();
    s.record_reservation_request_link(
        &c.dispatch_id,
        "turn-1",
        Some("acp-3"),
        Some("acp-3"),
        None,
        101,
    )
    .unwrap();
    b.waiting = Some(profile().root);
    s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, b.waiting, 102)
        .unwrap();
    b
}

fn transfer(s: &OrchestrationStore, b: &Binding) {
    let before = b.revision(s, false, 103).unwrap();
    b.transition(s, true, 104).unwrap();
    assert_eq!(projection(s), "reconnecting");
    assert_eq!(b.revision(s, true, 105).unwrap(), before);
    b.transition(s, false, 106).unwrap();
}

fn snapshot(s: &OrchestrationStore, label: &str) -> Value {
    s.build_snapshot_for_window("snapshot".into(), label, true)
        .unwrap()
        .tasks[0]
        .clone()
}

#[test]
fn r451_only_the_original_active_owner_receives_a_bound_redacted_tree_summary() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = setup(&mut s, true);
    let c = &b.claim;
    assert_eq!(s.verify_background_tree(c, None).unwrap(), None);
    assert!(b.confirm_tree(&s, Some(profile()), 103).is_err());
    assert!(snapshot(&s, "main")["acpRecoveredTree"].is_null());
    transfer(&s, &b);
    b.confirm_tree(&s, Some(profile()), 107).unwrap();
    let current = snapshot(&s, "main");
    assert_eq!(current["acpRecovery"], "reconnected");
    assert_eq!(current["acpRecoveredTree"], json!(profile()));
    assert_eq!(current["acpBackground"], json!(profile().root));
    assert!(current["acpRecoveredHistory"].is_null());
    assert!(snapshot(&s, "detached")["acpRecoveredTree"].is_null());
    let (seq, raw): (i64, String) = s
        .conn
        .query_row(
            "SELECT seq,projection_json FROM events WHERE event_type='dispatch.acp_tree_verified'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap(),
        json!(profile())
    );
    assert!(!raw.contains("private-"));
    assert_eq!(
        s.verify_background_tree(c, Some(profile())).unwrap(),
        Some(seq)
    );
    assert!(s.verify_background_tree(c, None).is_err());
    assert!(b.confirm_tree(&s, Some(profile()), 108).is_err());
    assert!(s.on_provider_idle(&c.dispatch_id, 109).is_err());
    assert_eq!(s.active_slot_count().unwrap(), 1);
    s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, None, 110)
        .unwrap();
    assert!(snapshot(&s, "main")["acpRecoveredTree"].is_null());
}

#[test]
fn r451_tree_registration_rejects_wrong_scope_missing_proof_inconsistent_depth_or_counts() {
    for issue in [
        "scope",
        "absent",
        "version",
        "depth",
        "max",
        "more-than-root",
        "none",
        "bad-root",
        "class",
        "root",
        "other",
        "reported",
        "mixed",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut b = setup(&mut s, issue != "scope");
        transfer(&s, &b);
        let mut summary = profile();
        match issue {
            "scope" | "absent" => {}
            "version" => summary.version = 2,
            "depth" => summary.levels = 1,
            "max" => summary.levels = 5,
            "more-than-root" => summary.total.terminals = 0,
            "none" => summary.levels = 0,
            "bad-root" => summary.root.subagents = 0,
            "class" => summary.total.subagents = 1,
            "root" => summary.root.terminals = 2,
            "other" => summary.total.other = 1,
            "reported" => summary.root.reported = false,
            "mixed" => b.prior_activity.push(summary.total),
            _ => unreachable!(),
        }
        assert!(
            b.confirm_tree(&s, (issue != "absent").then_some(summary), 107)
                .is_err(),
            "{issue}"
        );
        assert!(s.acp_recovered_tree(&b.claim.task_id).unwrap().is_none());
    }
    let mut overflow = profile();
    overflow.total.terminals = u32::MAX;
    assert!(!overflow.valid());
}

#[test]
fn r451_duplicate_modified_malformed_or_lost_registration_cannot_authorize_a_control() {
    for issue in [
        "duplicate",
        "malformed",
        "extra",
        "attempt",
        "lost",
        "fail",
        "replaced",
        "epoch",
        "wrong-dispatch",
        "stopped",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = setup(&mut s, true);
        transfer(&s, &b);
        b.confirm_tree(&s, Some(profile()), 107).unwrap();
        let mut claim = b.claim.clone();
        let update = |raw: Value| {
            s.conn.execute(
            "UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_tree_verified'",[raw.to_string()]
        ).unwrap()
        };
        match issue {
            "duplicate" => {
                s.append_event(
                    Some(&claim.run_id),
                    &claim.dispatch_id,
                    claim.epoch,
                    "dispatch.acp_tree_verified",
                    &json!(profile()),
                    108,
                )
                .unwrap();
            }
            "malformed" => {
                update(Value::Null);
            }
            "extra" => {
                let mut raw = json!(profile());
                raw["owner"] = json!("private-parent");
                update(raw);
            }
            "attempt" => {
                s.conn.execute("UPDATE events SET event_type='different' WHERE event_type='dispatch.acp_reconnecting'",[]).unwrap();
            }
            "lost" => {
                s.conn.execute("UPDATE events SET event_type='different' WHERE event_type='dispatch.acp_tree_verified'",[]).unwrap();
            }
            "fail" => {
                s.append_event(
                    Some(&claim.run_id),
                    &claim.dispatch_id,
                    claim.epoch,
                    "dispatch.acp_reconnect_failed",
                    &Value::Null,
                    109,
                )
                .unwrap();
            }
            "replaced" => {
                let mut other = profile();
                other.total.terminals = 3;
                update(json!(other));
            }
            "epoch" => claim.epoch += 1,
            "wrong-dispatch" => claim.dispatch_id = "other".to_owned(),
            "stopped" => {
                s.conn
                    .execute("UPDATE dispatches SET state='stopping'", [])
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            s.verify_background_tree(&claim, Some(profile())).is_err(),
            "{issue}"
        );
        if matches!(
            issue,
            "duplicate" | "malformed" | "extra" | "attempt" | "fail"
        ) {
            let response = snapshot(&s, "main");
            assert_eq!(response["acpRecovery"], "unverified");
            assert!(response["acpRecoveredTree"].is_null());
            assert!(!response.to_string().contains("private-parent"));
        }
    }
}

#[test]
fn r451_pending_tree_rechecks_hold_dispatch_approval_and_live_lease_scope() {
    for change in [
        "UPDATE dispatches SET state='stopping'",
        "UPDATE dispatches SET fenced_at=99",
        "UPDATE grants SET revoked_at=1",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.acpPeerRef','changed')",
        "UPDATE sessions SET native_session_ref='different'",
        "UPDATE sessions SET liveness='unverifiable'",
        "UPDATE events SET projection_json='null' WHERE event_type='dispatch.acp_background'",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = setup(&mut s, true);
        b.revision(&s, false, 103).unwrap();
        b.transition(&s, true, 104).unwrap();
        s.conn.execute(change, []).unwrap();
        assert!(b.revision(&s, true, 105).is_err(), "{change}");
        b.mark_failed(&s).unwrap();
        assert!(s.acp_recovered_tree(&b.claim.task_id).unwrap().is_none());
    }
}

#[tokio::test]
async fn r451_tree_recovery_rejects_a_revoked_original_lease_or_changed_vault_epoch() {
    for lock in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
        let runtime = OrchestrationSupervisor::new(
            host.clone(),
            SupervisorConfig {
                claude_binary: String::new(),
                cli_binary: None,
                worktree_base_dir: dir.path().into(),
                default_repo_root: None,
                proxy_url: None,
            },
        );
        let mut policy = serde_json::to_value(pin()).unwrap();
        policy["backgroundResume"] = json!(true);
        policy["backgroundTreeResume"] = json!(true);
        let mut b = host
            .commit(|s| seed(s, serde_json::from_value(policy).unwrap(), now_ms()))
            .unwrap();
        b.waiting = Some(profile().root);
        let file = publish(&runtime, &b).await;
        let epoch = host.vault_epoch();
        let verify = || verify_lease(&host, &host.store_guard().unwrap(), &b, &file, epoch);
        verify().unwrap();
        if lock {
            host.on_vault_locked(now_ms()).unwrap();
            host.on_vault_unlocked();
        } else {
            host.leases.revoke_for_dispatch(&b.claim.dispatch_id);
        }
        assert!(verify().is_err());
    }
}

#[path = "acp_tree_archive_record_tests.rs"]
mod mixed;
