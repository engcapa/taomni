//! A root-only live view cannot use a history-free recovery receipt.
use super::*;

fn direct(s: &mut OrchestrationStore) -> (Binding, AcpTreeSummary) {
    let mut b = binding(s, false);
    let mut summary = profile();
    let mut closed = AcpActivity {
        reported: true,
        subagents: 1,
        ..Default::default()
    };
    b.prior_activity.push(summary.root);
    summary.root.subagents = 0;
    summary.total = summary.root;
    summary.levels = 0;
    summary.version = 3;
    let direct = closed;
    closed.subagents = 2;
    closed.terminals = 1;
    closed.tool_calls = 1;
    summary.closed = Some(AcpTreeArchive {
        original_levels: 2,
        root: direct,
        total: closed,
    });
    b.closed_tree = Some(summary);
    b.waiting = Some(summary.root);
    s.record_acp_activity(
        &b.claim.dispatch_id,
        b.claim.epoch,
        &b.session,
        b.waiting,
        102,
    )
    .unwrap();
    (b, summary)
}

#[test]
fn r1411_only_the_matching_versioned_history_can_attach_the_remaining_direct_work() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let (b, expected) = direct(&mut s);
    assert!(
        b.revision(&s, false, 103)
            .unwrap()
            .1
            .contains("acp.tree-history.v3")
    );
    transfer(&s, &b);
    let claim = &b.claim;
    assert_eq!(snapshot(&s, "main")["acpRecovery"], "unverified");
    assert!(b.confirm_tree(&s, None, 107).is_err());
    assert!(b.confirm_tree(&s, Some(combined(true)), 107).is_err());
    b.confirm_tree(&s, Some(expected), 107).unwrap();
    let main = snapshot(&s, "main");
    assert_eq!(main["acpRecovery"], "reconnected");
    assert_eq!(main["acpRecoveredTree"], json!(expected));
    assert_eq!(main["acpBackground"], json!(expected.root));
    assert!(main["acpRecoveredHistory"].is_null());
    assert!(snapshot(&s, "other")["acpRecoveredTree"].is_null());
    assert!(
        s.verify_background_tree(claim, Some(expected))
            .unwrap()
            .is_some()
    );
    assert!(s.verify_background_tree(claim, None).is_err());
    assert!(s.verify_background_history(claim, None).is_err());
    assert!(s.on_provider_idle(&claim.dispatch_id, 108).is_err());
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(b.confirm_tree(&s, Some(expected), 109).is_err());
}

#[test]
fn r1411_closed_tree_checks_the_first_background_counts_and_complete_recovery_sequence() {
    for stage in ["history", "start", "success", "tree"] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let (mut b, expected) = direct(&mut s);
        if stage == "history" {
            b.prior_activity[0].subagents = 0;
            assert!(b.revision(&s, false, 103).is_err());
            continue;
        }
        transfer(&s, &b);
        b.confirm_tree(&s, Some(expected), 107).unwrap();
        let kind = match stage {
            "start" => "dispatch.acp_reconnecting",
            "success" => "dispatch.acp_reconnected",
            "tree" => "dispatch.acp_tree_verified",
            _ => unreachable!(),
        };
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE events SET projection_json='{}' WHERE event_type=?1",
                    [kind],
                )
                .unwrap(),
            1
        );
        assert!(s.verify_background_tree(&b.claim, Some(expected)).is_err());
        assert!(s.verify_background_tree(&b.claim, None).is_err());
        let main = snapshot(&s, "main");
        assert_eq!(main["acpRecovery"], "unverified");
        assert!(main["acpRecoveredTree"].is_null());
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r1411_root_history_rejects_empty_origins_live_descendants_and_synthetic_direct_receipts() {
    let (_, expected) = direct(&mut OrchestrationStore::open_in_memory("g").unwrap());
    assert!(expected.valid());
    for cause in [
        "no-tree", "version", "flat", "branch", "nonroot", "depth", "missing", "empty", "extra",
        "overflow",
    ] {
        let mut data = expected;
        let archive = data.closed.as_mut().unwrap();
        match cause {
            "no-tree" => data.closed = None,
            "version" => data.version = 2,
            "flat" => archive.original_levels = 0,
            "branch" => data.levels = 1,
            "nonroot" => data.total.subagents = 1,
            "depth" => archive.original_levels = 3,
            "missing" => archive.root = AcpActivity::default(),
            "empty" => {
                data.root = AcpActivity::default();
                data.total = data.root;
            }
            "extra" => archive.root.terminals = 2,
            "overflow" => archive.total.subagents = u32::MAX,
            _ => unreachable!(),
        }
        assert!(!data.valid(), "{cause}");
    }
    let mut mixed = combined(true);
    mixed.version = 3;
    assert!(!mixed.valid());
}
