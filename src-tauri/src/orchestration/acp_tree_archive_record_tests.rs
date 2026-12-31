//! One registration binds both the direct and descendant history to the
//! actual read-only dispatch. Counts never grant a control by themselves.
use super::*;

#[path = "acp_tree_root_record_tests.rs"]
mod root_history;
use crate::orchestration::acp_activity::AcpTreeArchive;

fn combined(with_root: bool) -> AcpTreeSummary {
    let mut summary = profile();
    let closed = AcpTreeArchive {
        original_levels: 3,
        root: AcpActivity {
            reported: with_root,
            terminals: u32::from(with_root),
            ..Default::default()
        },
        total: AcpActivity {
            reported: true,
            terminals: 1 + u32::from(with_root),
            tool_calls: 1,
            subagents: 1,
            other: 0,
        },
    };
    summary.version = 2;
    summary.closed = Some(closed);
    summary
}

fn binding(s: &mut OrchestrationStore, with_root: bool) -> Binding {
    let mut data = serde_json::to_value(pin()).unwrap();
    data["backgroundResume"] = json!(true);
    data["backgroundTreeResume"] = json!(true);
    data["backgroundTreeHistoryResume"] = json!(true);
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
    b.closed_tree = Some(combined(with_root));
    b.waiting = Some(profile().root);
    if with_root {
        let prior = AcpActivity {
            terminals: 2,
            ..profile().root
        };
        b.prior_activity.push(prior);
        s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, Some(prior), 101)
            .unwrap();
    }
    s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, b.waiting, 102)
        .unwrap();
    b
}

#[test]
fn r471_held_dispatch_requires_companion_receipts_and_keeps_direct_and_nested_history_separate() {
    for with_root in [false, true] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = binding(&mut s, with_root);
        let expected = combined(with_root);
        let c = &b.claim;
        assert!(b.confirm_tree(&s, Some(expected), 102).is_err());
        assert!(s.acp_recovered_tree(&c.task_id).unwrap().is_none());
        let ready = b.revision(&s, false, 103).unwrap();
        assert!(ready.1.contains("acp.tree-history.v2"));
        b.transition(&s, true, 104).unwrap();
        assert!(s.verify_background_tree(c, None).is_err());
        assert_eq!(snapshot(&s, "main")["acpRecovery"], "reconnecting");
        assert_eq!(b.revision(&s, true, 105).unwrap(), ready);
        b.transition(&s, false, 106).unwrap();
        assert_eq!(snapshot(&s, "main")["acpRecovery"], "unverified");
        assert!(s.verify_background_tree(c, None).is_err());
        assert!(b.confirm_tree(&s, Some(profile()), 107).is_err());
        assert!(b.confirm_tree(&s, None, 107).is_err());
        b.confirm_tree(&s, Some(expected), 107).unwrap();
        let main = snapshot(&s, "main");
        assert!(s.verify_background_history(c, None).is_err());
        assert_eq!(main["acpRecovery"], "reconnected");
        assert_eq!(main["acpRecoveredTree"], json!(expected));
        assert_eq!(main["acpBackground"], json!(profile().root));
        assert!(main["acpRecoveredHistory"].is_null());
        assert!(snapshot(&s, "detached")["acpRecoveredTree"].is_null());
        assert!(
            s.verify_background_tree(c, Some(expected))
                .unwrap()
                .is_some()
        );
        assert!(s.verify_background_tree(c, Some(profile())).is_err());
        assert!(
            s.verify_background_tree(c, Some(combined(!with_root)))
                .is_err()
        );
        assert!(s.verify_background_tree(c, None).is_err());
        assert!(b.confirm_tree(&s, Some(expected), 108).is_err());
        assert!(s.on_provider_idle(&c.dispatch_id, 109).is_err());
        assert_eq!(s.active_slot_count().unwrap(), 1);
        let value: String = s
            .conn
            .query_row(
                "SELECT projection_json FROM events WHERE event_type='dispatch.acp_reconnected'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&value).unwrap(),
            json!({"treeHistory":expected})
        );
        assert!(!value.contains("private-"));
        s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, None, 110)
            .unwrap();
        assert!(snapshot(&s, "main")["acpRecoveredTree"].is_null());
        s.conn
            .execute(
                "UPDATE dispatches SET state='settled',settled_at=111,slot_held=0 WHERE id=?1",
                [&c.dispatch_id],
            )
            .unwrap();
        s.conn
            .execute(
                "UPDATE tasks SET active_dispatch_id=NULL WHERE id=?1",
                [&c.task_id],
            )
            .unwrap();
        assert_eq!(
            s.acp_recovery_status(&c.task_id).unwrap(),
            Some(("reconnected", None))
        );
        assert!(s.verify_background_tree(c, Some(expected)).is_err());
    }
}

#[test]
fn r471_replaced_mixed_success_or_tree_receipt_cannot_degrade_to_direct_controls() {
    for cause in [
        "marker",
        "counts",
        "remove",
        "extra",
        "downgrade",
        "another-tree",
        "duplicate",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = binding(&mut s, true);
        let expected = combined(true);
        transfer(&s, &b);
        b.confirm_tree(&s, Some(expected), 107).unwrap();
        match cause {
            "marker" => {
                s.conn.execute("UPDATE events SET projection_json='null' WHERE event_type='dispatch.acp_reconnected'",[]).unwrap();
            }
            "counts" => {
                s.conn.execute("UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_reconnected'",
                [json!({"treeHistory":combined(false)}).to_string()]).unwrap();
            }
            "remove" => {
                s.conn.execute("UPDATE events SET event_type='different' WHERE event_type='dispatch.acp_tree_verified'",[]).unwrap();
            }
            "extra" => {
                s.conn.execute("UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_reconnected'",
                [json!({"treeHistory":expected,"extra":"private"}).to_string()]).unwrap();
            }
            "downgrade" => {
                s.conn.execute("UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_tree_verified'",
                [json!(profile()).to_string()]).unwrap();
            }
            "another-tree" => {
                s.conn.execute("UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_tree_verified'",
                [json!(combined(false)).to_string()]).unwrap();
            }
            "duplicate" => {
                s.append_event(
                    Some(&b.claim.run_id),
                    &b.claim.dispatch_id,
                    b.claim.epoch,
                    "dispatch.acp_tree_verified",
                    &json!(expected),
                    108,
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            s.verify_background_tree(&b.claim, Some(expected)).is_err(),
            "{cause}"
        );
        assert!(s.verify_background_tree(&b.claim, None).is_err());
        let view = snapshot(&s, "main");
        assert_eq!(view["acpRecovery"], "unverified", "{cause}");
        assert!(view["acpRecoveredHistory"].is_null());
        assert!(view["acpRecoveredTree"].is_null());
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r471_mixed_authorization_rechecks_prior_counts_original_approval_and_actual_activity() {
    for issue in [
        "missing",
        "moved",
        "legacy",
        "disabled",
        "additional",
        "progress",
        "approval",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut b = binding(&mut s, true);
        b.revision(&s, false, 103).unwrap();
        b.transition(&s, true, 104).unwrap();
        let c = &b.claim;
        match issue {
            "missing" => b.prior_activity.clear(),
            "moved" => b.prior_activity[0].tool_calls += 1,
            "legacy" => b.closed_tree = Some(profile()),
            "disabled" => {
                let mut old = serde_json::to_value(&b.pin).unwrap();
                old.as_object_mut()
                    .unwrap()
                    .remove("backgroundTreeHistoryResume");
                b.pin = serde_json::from_value(old).unwrap();
            }
            "additional" => {
                s.append_event(
                    Some(&c.run_id),
                    &c.dispatch_id,
                    c.epoch,
                    "dispatch.acp_background",
                    &json!(b.waiting),
                    105,
                )
                .unwrap();
            }
            "progress" => {
                s.conn.execute("UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_background'",[json!(profile().root).to_string()]).unwrap();
            }
            "approval" => {
                s.conn.execute("UPDATE tasks SET spec_json=json_set(spec_json,'$.acpPeerRef','changed') WHERE id=?1",[&c.task_id]).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(b.revision(&s, true, 106).is_err(), "{issue}");
        assert!(snapshot(&s, "main")["acpRecoveredTree"].is_null());
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r471_mixed_shape_rejects_implicit_archive_or_impossible_root_and_total_counts() {
    let mut legacy = json!(profile());
    legacy["closed"] = Value::Null;
    assert!(serde_json::from_value::<AcpTreeSummary>(legacy).is_err());
    for cause in [
        "legacy", "empty", "reported", "root", "overflow", "limit", "nested", "levels", "zero",
    ] {
        let mut summary = combined(true);
        let archive = summary.closed.as_mut().unwrap();
        match cause {
            "legacy" => summary.version = 1,
            "empty" => archive.total = AcpActivity::default(),
            "reported" => archive.root.reported = false,
            "root" => archive.root.terminals = 3,
            "overflow" => archive.total.tool_calls = u32::MAX,
            "limit" => archive.total.terminals = 30,
            "nested" => archive.total.subagents = 0,
            "levels" => archive.original_levels = 4,
            "zero" => archive.original_levels = 0,
            _ => unreachable!(),
        }
        assert!(!summary.valid(), "{cause}");
    }
}
