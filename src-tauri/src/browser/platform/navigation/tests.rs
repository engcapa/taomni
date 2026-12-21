use super::*;

const A: &str = "https://example.org/a";
const B: &str = "https://example.org/b";

fn url(value: &str) -> Option<String> {
    Some(value.to_string())
}

#[test]
fn same_url_a_then_b_retires_a_identity_and_accepts_only_b() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 10, url(A)));
    assert!(gate.accept_commit(1, Some(10)).is_some());
    assert!(gate.accept_finish(1, Some(10)).is_some());
    // Explicit Core request B with fresh epoch (same URL A is still new).
    assert!(gate.supersede(2));
    assert!(gate.admit_start(2, 11, url(A)));
    // Late completion/failure from A's id never gets epoch 2.
    assert_eq!(gate.accept_completion(2, Some(10)), None);
    assert_eq!(gate.accept_failure(2, Some(10)), None);
    assert_eq!(gate.accept_completion(2, Some(11)), Some(2));
    assert!(gate.accept_commit(2, Some(11)).is_some());
    assert!(gate.accept_finish(2, Some(11)).is_some());
}

#[test]
fn a_callbacks_between_b_issue_and_start_and_after_b_start_are_rejected() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.accept_finish(1, Some(1)).is_some());
    assert!(gate.supersede(2));
    // Mac binds returned B navigation before B's didStart.
    assert!(gate.finish_issue(2, 2, url(B)));
    // A completion/failure/source before B start.
    assert_eq!(gate.accept_completion(2, Some(1)), None);
    assert_eq!(gate.accept_failure(2, Some(1)), None);
    assert_eq!(
        gate.accept_source_change(2, true, A),
        SourceDecision::Ignore
    );
    // B start is accepted for the bound identity.
    assert!(gate.admit_start(2, 2, url(B)));
    // A late completion/failure/source after B start.
    assert_eq!(gate.accept_completion(2, Some(1)), None);
    assert_eq!(gate.accept_failure(2, Some(1)), None);
    assert_eq!(
        gate.accept_source_change(2, true, A),
        SourceDecision::Ignore
    );
    assert!(matches!(
        gate.accept_source_change(2, true, B),
        SourceDecision::Accept {
            epoch: 2,
            newly_committed: true
        }
    ));
    assert!(gate.accept_commit(2, Some(2)).is_some());
    assert!(gate.accept_finish(2, Some(2)).is_some());
}

#[test]
fn b_failure_requires_admitted_b_identity_and_old_a_cannot_claim() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.supersede(2));
    assert!(gate.finish_issue(2, 2, url(B)));
    // Old retired A and unknown ids cannot claim or consume B.
    assert_eq!(gate.accept_failure(2, Some(1)), None);
    assert_eq!(gate.accept_failure(2, Some(99)), None);
    assert_eq!(gate.accept_completion(2, Some(1)), None);
    assert_eq!(gate.accept_completion(2, Some(99)), None);
    assert_eq!(gate.active_id(), Some(2));
    assert_eq!(gate.accept_failure(2, Some(2)), Some(2));
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_failure(2, Some(2)), None);
    assert!(gate.admit_start(2, 3, url(A)));
}

#[test]
fn page_cancel_and_unknown_failure_do_not_pollute_successor() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.accept_finish(1, Some(1)).is_some());
    // Unknown pre-start id is not accepted as a terminal for A or a successor.
    assert_eq!(gate.accept_failure(1, Some(2)), None);
    assert_eq!(gate.active_id(), Some(1));
    assert_eq!(gate.accept_failure(1, Some(1)), Some(1));
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_failure(1, Some(1)), None);
    assert!(gate.admit_start(1, 3, url(B)));
    assert_eq!(gate.accept_completion(1, Some(1)), None);
    assert_eq!(gate.accept_failure(1, Some(3)), Some(1));
    assert!(gate.admit_start(1, 4, url(B)));
}

#[test]
fn prestart_allowed_failure_and_redirect_identity() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.accept_finish(1, Some(1)).is_some());
    assert!(gate.supersede(2));
    // Core-issued B is bound before its pre-start failure; unknown/old ids are
    // rejected and matching B failure terminates only B.
    assert!(gate.finish_issue(2, 2, url(B)));
    assert_eq!(gate.accept_failure(2, Some(1)), None);
    assert_eq!(gate.accept_failure(2, Some(9)), None);
    assert_eq!(gate.accept_failure(2, Some(2)), Some(2));
    assert!(gate.admit_start(2, 3, url(A)));
    assert!(gate.admit_redirect(2, 3, url(B)));
    assert!(matches!(
        gate.accept_source_change(2, true, B),
        SourceDecision::Accept { epoch: 2, .. }
    ));
    assert!(gate.accept_commit(2, Some(3)).is_some());
    assert!(gate.accept_finish(2, Some(3)).is_some());
}

#[test]
fn unknown_identities_and_idempotent_same_url_are_strict() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 5, url(A)));
    assert_eq!(gate.accept_completion(1, None), None);
    assert_eq!(gate.accept_completion(1, Some(0)), None);
    assert_eq!(gate.accept_commit(1, None), None);
    assert!(gate.accept_commit(1, Some(5)).is_some());
    assert!(gate.accept_finish(1, Some(5)).is_some());
    // Same epoch ensure_view idempotent does not drop active/committed.
    assert!(!gate.supersede(1));
    assert!(gate.active().is_some_and(|active| active.committed));
    // Same-document update accepted only after commit.
    assert!(matches!(
        gate.accept_source_change(1, false, A),
        SourceDecision::Accept {
            newly_committed: false,
            ..
        }
    ));
}

#[test]
fn source_and_kvo_require_admitted_current_document() {
    let mut gate = NavigationGate::new(1);
    assert_eq!(
        gate.accept_source_change(1, true, A),
        SourceDecision::Ignore
    );
    assert!(gate.admit_start(1, 7, url(A)));
    // Provisional old URI does not match admitted target B.
    assert_eq!(gate.allow_page_uri(1, B), None);
    assert_eq!(gate.allow_page_uri(1, A), Some(1));
    assert_eq!(
        gate.accept_source_change(1, true, B),
        SourceDecision::Ignore
    );
    assert!(matches!(
        gate.accept_source_change(1, true, A),
        SourceDecision::Accept {
            newly_committed: true,
            ..
        }
    ));
    assert!(gate.allow_page_uri(1, B).is_some());
    assert!(matches!(
        gate.accept_source_change(1, false, B),
        SourceDecision::Accept {
            newly_committed: false,
            ..
        }
    ));
    gate.retire_active();
    assert_eq!(gate.document_epoch(1), None);
    assert_eq!(gate.allow_page_uri(1, A), None);
}

#[test]
fn sync_did_start_before_returned_navigation_binding_is_accepted_once() {
    let mut gate = NavigationGate::new(2);
    // didStart fires synchronously while loadRequest is in progress.
    assert!(gate.admit_start(2, 9, url(B)));
    // loadRequest returns the same navigation object.
    assert!(gate.finish_issue(2, 9, url(B)));
    assert_eq!(gate.accept_completion(2, Some(9)), Some(2));
    assert!(gate.accept_commit(2, Some(9)).is_some());
    assert!(gate.accept_finish(2, Some(9)).is_some());
}

#[test]
fn download_origin_is_bound_to_view_generation_and_live_view() {
    let origin = ViewOrigin::new(77, 4, Some(9));
    assert!(origin.matches(Some(77), true, Some(4), Some((4, 9))));
    // Retired/quarantined view, replacement view or newer request epoch.
    assert!(!origin.matches(Some(78), true, Some(4), Some((4, 9))));
    assert!(!origin.matches(Some(77), false, Some(4), Some((4, 9))));
    assert!(!origin.matches(Some(77), true, Some(5), Some((4, 9))));
    assert!(!origin.matches(None, true, Some(4), Some((4, 9))));
    // An accepted in-flight origin continues while its exact view lives.
    assert!(origin.matches(Some(77), true, Some(4), Some((4, 9))));
}

#[test]
fn explicit_action_issue_retires_and_noop_restores_old_identity() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.accept_finish(1, Some(1)).is_some());
    let previous = gate.begin_issue(1).expect("previous active identity");
    assert!(gate.active().is_none());
    // Explicit back/forward/reload issuance retires A before the native call.
    assert_eq!(gate.accept_completion(1, Some(1)), None);
    assert_eq!(gate.accept_failure(1, Some(1)), None);
    // A no-op action (no returned navigation) restores the old document.
    gate.restore_issue(1, previous);
    assert_eq!(gate.accept_completion(1, Some(1)), Some(1));
    // A real returned navigation binds the new identity.
    let previous = gate.begin_issue(1).expect("previous active identity");
    assert!(gate.finish_issue(1, 2, url(B)));
    assert_eq!(gate.accept_completion(1, Some(1)), None);
    assert_eq!(gate.accept_completion(1, Some(2)), Some(1));
    assert!(gate.accept_commit(1, Some(2)).is_some());
    assert!(gate.accept_finish(1, Some(2)).is_some());
    let _ = previous;
}

#[test]
fn download_intake_stays_bound_until_async_plan_and_rejects_late_origins() {
    let mut gate = NavigationGate::new(2);
    assert!(gate.admit_start(2, 10, url(A)));
    let epoch = gate.document_epoch(2).expect("admitted document epoch");
    let normal_origin = ViewOrigin::new(7, epoch, Some(10));
    // Normal intake and async classification on the same live view/epoch.
    assert!(normal_origin.matches(Some(7), true, Some(epoch), Some((epoch, 10))));
    assert!(normal_origin.matches(Some(7), true, Some(epoch), Some((epoch, 10))));
    // Quarantine/retire or replacement view fails closed.
    assert!(!normal_origin.matches(Some(7), false, Some(epoch), Some((epoch, 10))));
    assert!(!normal_origin.matches(Some(8), true, Some(epoch), Some((epoch, 10))));
    // A superseding Core request advances the view epoch; the old intake
    // must not become an offer for the successor document.
    assert!(gate.supersede(3));
    assert!(!normal_origin.matches(Some(7), true, Some(3), Some((3, 10))));
    assert!(gate.admit_start(3, 11, url(B)));
    assert!(gate.document_epoch(3).is_some());
    assert!(!normal_origin.matches(Some(7), true, Some(3), Some((3, 10))));
}

#[test]
fn reveal_after_bounds_snapshot_rechecks_live_view() {
    // Snapshot showed live, but a synchronous rejection during positioning
    // makes the re-check false and prevents SetIsVisible(true).
    assert!(!allow_reveal(true, false));
    assert!(!allow_reveal(false, true));
    assert!(allow_reveal(true, true));
}
#[test]
fn redirect_must_keep_admitted_native_id_and_cannot_rebind_to_old_a() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 10, url(A)));
    // Core advances epoch to B before native A redirect/failure arrives.
    assert!(gate.supersede(2));
    assert!(!gate.admit_redirect(2, 10, url(B)));
    assert_eq!(gate.accept_completion(2, Some(10)), None);
    assert!(gate.admit_start(2, 11, url(A)));
    // A late redirect with old id 10 must not overwrite admitted B id 11.
    assert!(!gate.admit_redirect(2, 10, url(B)));
    assert_eq!(gate.active_id(), Some(11));
    assert_eq!(gate.accept_completion(2, Some(10)), None);
    assert_eq!(gate.accept_failure(2, Some(10)), None);
    // B's own redirect keeps id 11 and proceeds normally.
    assert!(gate.admit_redirect(2, 11, url(B)));
    assert!(matches!(
        gate.accept_source_change(2, true, B),
        SourceDecision::Accept {
            epoch: 2,
            newly_committed: true
        }
    ));
    assert!(gate.accept_commit(2, Some(11)).is_some());
    assert!(gate.accept_finish(2, Some(11)).is_some());
    assert_eq!(gate.accept_completion(2, Some(11)), Some(2));
}

#[test]
fn failure_unknown_unadmitted_and_same_url_successor_are_strict() {
    let mut gate = NavigationGate::new(1);
    assert_eq!(gate.accept_failure(1, Some(42)), None);
    assert!(gate.admit_start(1, 10, url(A)));
    assert!(gate.accept_commit(1, Some(10)).is_some());
    assert!(gate.accept_finish(1, Some(10)).is_some());
    assert!(gate.supersede(2));
    assert!(gate.admit_start(2, 11, url(A)));
    assert_eq!(gate.accept_failure(2, Some(10)), None);
    assert_eq!(gate.accept_failure(2, Some(99)), None);
    assert_eq!(gate.accept_failure(2, Some(11)), Some(2));
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_failure(2, Some(11)), None);
    assert!(gate.admit_start(2, 12, url(A)));
    assert!(gate.accept_commit(2, Some(12)).is_some());
    assert!(gate.accept_finish(2, Some(12)).is_some());
}

#[test]
fn issued_sync_callbacks_are_bound_to_candidate_identity_only() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    assert!(gate.accept_finish(1, Some(1)).is_some());
    let previous = gate.begin_issue(1).expect("previous active");
    // Old A id is retired while native load is in flight.
    assert_eq!(gate.accept_completion(1, Some(1)), None);
    assert_eq!(gate.accept_failure(1, Some(1)), None);
    assert!(!gate.admit_start(1, 1, url(A)));
    // Synchronous didStart binds candidate 9; a different sync id is rejected.
    assert!(gate.admit_start(1, 9, url(B)));
    assert!(!gate.admit_start(1, 10, url(B)));
    assert!(gate.finish_issue(1, 9, url(B)));
    assert_eq!(gate.accept_completion(1, Some(9)), Some(1));
    assert_eq!(gate.accept_completion(1, Some(1)), None);
    gate.restore_issue(1, previous.clone());
    // A returned mismatched id fails closed and retires the candidate.
    let _ = gate.begin_issue(1);
    assert!(gate.admit_start(1, 11, url(B)));
    assert!(!gate.finish_issue(1, 12, url(B)));
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_completion(1, Some(11)), None);
    assert!(gate.admit_start(1, 13, url(B)));
}

#[test]
fn windows_completion_without_source_changed_commits_and_allows_next_navigation() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 10, url(A)));
    // NavigationCompleted(success) with no SourceChanged (reload/same URL).
    assert_eq!(gate.complete_navigation(1, Some(10), true), Some(1));
    assert!(gate.active().is_some_and(|active| active.committed));
    // Next legal in-page link C (different id) is admitted after commit.
    assert!(gate.admit_start(1, 11, url(A)));
    assert_eq!(gate.complete_navigation(1, Some(11), true), Some(1));
    assert!(gate.admit_start(1, 12, url(B)));
    assert!(matches!(
        gate.accept_source_change(1, false, B),
        SourceDecision::Ignore
    ));
    assert!(matches!(
        gate.accept_source_change(1, false, B),
        SourceDecision::Ignore
    ));
    // Successful completion makes same-document history/URI updates valid.
    assert_eq!(gate.complete_navigation(1, Some(12), true), Some(1));
    assert!(matches!(
        gate.accept_source_change(1, false, B),
        SourceDecision::Accept {
            newly_committed: false,
            ..
        }
    ));
    // Failed/cancelled terminal retires identity and allows a later new nav.
    assert!(gate.admit_start(1, 13, url(A)));
    assert_eq!(gate.complete_navigation(1, Some(13), false), Some(1));
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_completion(1, Some(13)), None);
    assert!(gate.admit_start(1, 14, url(B)));
    assert_eq!(gate.complete_navigation(1, Some(14), true), Some(1));
}

#[test]
fn policy_intents_bind_origin_and_reject_stale_or_expired_entries() {
    let mut table = PolicyIntentTable::default();
    let origin = ViewOrigin::new(7, 4, Some(10));
    let intent = || PolicyIntent {
        tab_id: "tab-1".into(),
        origin: origin.clone(),
        request_key: "GET https://example.org/file".into(),
        created_at_ms: 1_000,
    };
    let _ = table.record(99, intent());
    assert_eq!(table.len(), 1);
    // Wrong action/request key fails closed and consumes the entry.
    assert_eq!(
        table.take_valid(99, "tab-1", "GET https://example.org/other", |_| true),
        None
    );
    let _ = table.record(99, intent());
    // Same view and epoch but a newer admitted navigation id invalidates A.
    assert_eq!(
        table.take_valid(99, "tab-1", "GET https://example.org/file", |candidate| {
            candidate.matches(Some(7), true, Some(4), Some((4, 11)))
        }),
        None
    );
    let _ = table.record(99, intent());
    assert_eq!(
        table.take_valid(99, "tab-1", "GET https://example.org/file", |candidate| {
            candidate.matches(Some(7), true, Some(4), Some((4, 10)))
        }),
        Some(origin.clone())
    );
    let _ = table.record(100, intent());
    let removed = table.prune(1_000 + 31_000, 30_000, |_| true);
    assert_eq!(removed, vec![100]);
    assert_eq!(table.len(), 0);
    let _ = table.record(101, intent());
    let removed = table.forget_tab("tab-1");
    assert_eq!(removed, vec![101]);
    assert_eq!(table.len(), 0);
}

#[test]
fn navigation_id_table_never_reuses_address_identity_after_eviction() {
    let mut table = NavigationIdTable::default();
    let first = table.register(0x1000);
    assert_eq!(first.kind, NavigationRegistrationKind::New);
    let first_id = first.id.expect("id");
    assert_eq!(table.resolve(0x1000), Some(first_id));
    // The same still-live native object keeps its identity, never a new one.
    assert_eq!(table.register(0x1000).id, Some(first_id));
    table.retire(first_id);
    let retired = table.register(0x1000);
    assert_eq!(retired.kind, NavigationRegistrationKind::Retired);
    assert_eq!(retired.id, Some(first_id));
    // Fill the bounded table; all existing bindings remain protected and the
    // table saturates rather than evicting a still-possible callback object.
    for index in 0..(MAX_TRACKED_NAVIGATIONS - 1) {
        let reg = table.register(0x2000 + index as u64);
        assert_eq!(reg.kind, NavigationRegistrationKind::New);
    }
    assert_eq!(table.len(), MAX_TRACKED_NAVIGATIONS);
    let over = table.register(0x9000);
    assert_eq!(over.kind, NavigationRegistrationKind::Saturated);
    assert_eq!(over.id, None);
    assert!(table.is_saturated());
    assert_eq!(table.resolve(0x1000), Some(first_id));
    assert_eq!(table.len(), MAX_TRACKED_NAVIGATIONS);
    // Even an address that was never registered stays rejected while sticky
    // saturation is active; only a fresh physical-view table recovers.
    assert_eq!(
        table.register(0x9001).kind,
        NavigationRegistrationKind::Saturated
    );
    let mut rebuilt = NavigationIdTable::default();
    let fresh = rebuilt.register(0x1000);
    assert_eq!(fresh.kind, NavigationRegistrationKind::New);
    assert!(fresh.id.is_some());
    assert_eq!(rebuilt.resolve(0x1000), fresh.id);
}

#[test]
fn navigation_gate_saturation_rejects_new_attribution_but_allows_terminal_cleanup() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 10, url(A)));
    assert!(gate.accept_commit(1, Some(10)).is_some());
    gate.saturate();
    assert!(gate.is_saturated());
    assert!(!gate.admit_start(1, 11, url(B)));
    assert!(!gate.finish_issue(1, 11, url(B)));
    assert_eq!(gate.accept_completion(1, Some(10)), Some(1));
    assert!(gate.accept_failure(1, Some(10)).is_some());
    let mut rebuilt = NavigationGate::new(2);
    assert!(!rebuilt.is_saturated());
    assert!(rebuilt.admit_start(2, 12, url(B)));
}

#[test]
fn response_ambiguity_capacity_is_sticky_and_oldest_late_response_never_becomes_b() {
    let mut table = ResponseExpectationTable::default();
    for id in 10..(10 + 8) {
        table.expect(ViewOrigin::new(7, 4, Some(id)));
        table.retire(Some(id), false);
    }
    assert_eq!(table.tracked_ids().len(), 8);
    table.expect(ViewOrigin::new(7, 4, Some(99)));
    table.retire(Some(99), false);
    assert!(table.is_saturated());
    assert!(table.is_ambiguous());
    // Clearing other ambiguity markers does not make the untracked oldest
    // late response or B look resolved.
    for id in 11..(10 + 8) {
        table.finish_navigation(id);
    }
    assert!(table.is_saturated());
    assert_eq!(table.take_response(Some(100)), None);
    table.clear();
    assert!(!table.is_saturated());
    let b = ViewOrigin::new(7, 4, Some(100));
    table.expect(b.clone());
    assert_eq!(table.take_response(Some(100)), Some(b));
}

#[test]
fn response_expectations_reject_late_response_until_retired_failure_clears_ambiguity() {
    let mut table = ResponseExpectationTable::default();
    let origin_a = ViewOrigin::new(7, 4, Some(10));
    let origin_b = ViewOrigin::new(7, 4, Some(11));
    table.expect(origin_a.clone());
    // A provisional A is superseded by B: A's undecided response is ambiguous.
    table.retire(Some(10), false);
    table.expect(origin_b.clone());
    assert!(table.is_ambiguous());
    // Late A response policy cannot be attributed to B by current snapshot.
    assert_eq!(table.take_response(Some(11)), None);
    // B response policy is also conservatively rejected while ambiguity is open.
    assert_eq!(table.peek_response(Some(11)), None);
    // A's terminal failure clears its ambiguity; B's response now binds to B.
    table.finish_navigation(10);
    assert!(!table.is_ambiguous());
    assert_eq!(table.peek_response(Some(11)), Some(origin_b.clone()));
    assert_eq!(table.take_response(Some(11)), Some(origin_b));
    // Once consumed, a duplicate response has no origin.
    assert_eq!(table.take_response(Some(11)), None);
}

#[test]
fn download_origin_rejects_same_epoch_new_navigation_and_invalid_blank_rules() {
    let origin = ViewOrigin::new(7, 4, Some(10));
    assert!(origin.matches(Some(7), true, Some(4), Some((4, 10))));
    assert!(!origin.matches(Some(7), true, Some(4), Some((4, 11))));
    assert!(!origin.matches(Some(8), true, Some(4), Some((4, 10))));
    assert!(!origin.matches(Some(7), false, Some(4), Some((4, 10))));
    assert!(!origin.matches(Some(7), true, Some(5), Some((5, 10))));
    // Frame-agnostic Linux policy allows legal frame-local srcdoc; actual
    // top-level invalid checks still reject it when not initial blank.
    assert!(is_frame_srcdoc_uri("about:srcdoc"));
    assert!(!is_frame_srcdoc_uri("https://example.org/frame"));
    assert!(is_invalid_top_level_document("about:srcdoc", false));
    // Actual top-level invalid-document check preserves only real initial blank.
    assert!(!is_invalid_top_level_document("about:blank", true));
    assert!(!is_invalid_top_level_document("", true));
    assert!(is_invalid_top_level_document("about:blank", false));
    assert!(is_invalid_top_level_document("javascript:alert(1)", true));
    assert!(!is_invalid_top_level_document(
        "https://example.org/a",
        false
    ));
}

#[test]
fn linux_frame_policy_is_frame_agnostic_and_keeps_per_frame_safety() {
    use crate::browser::platform::decide::{NavigationVerdict, classify_navigation_url};
    // A legal child-frame HTTP URL is allowed regardless of any top-level
    // pending target; the policy decision has no pending-URI mismatch gate.
    assert_eq!(
        classify_navigation_url("https://example.org/child-frame"),
        NavigationVerdict::Allow
    );
    assert!(is_frame_srcdoc_uri("about:srcdoc"));
    assert!(is_frame_srcdoc_uri(" ABOUT:SRCDOC "));
    // Unsafe schemes/addresses remain rejected in every frame.
    assert!(matches!(
        classify_navigation_url("javascript:alert(1)"),
        NavigationVerdict::Blocked { .. }
    ));
    assert!(matches!(
        classify_navigation_url("file:///etc/passwd"),
        NavigationVerdict::Blocked { .. }
    ));
    // If an illegal/blank document ever becomes the actual top level, the
    // independent security check quarantines it unless it is the real initial
    // blank.
    assert!(is_invalid_top_level_document("about:srcdoc", false));
    assert!(is_invalid_top_level_document("about:blank", false));
}

#[test]
fn committed_action_origin_requires_committed_active_identity() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 10, url(A)));
    assert_eq!(gate.committed_document_identity(1), None);
    assert!(gate.accept_commit(1, Some(10)).is_some());
    assert_eq!(gate.committed_document_identity(1), Some((1, 10)));
    assert!(gate.supersede(2));
    assert!(gate.admit_start(2, 11, url(A)));
    // A provisional successor cannot become an action-download source.
    assert_eq!(gate.committed_document_identity(2), None);
}

#[test]
fn top_level_method_resolution_keeps_missing_or_unknown_unknown() {
    assert_eq!(
        resolve_top_level_method(Some("GET"), Some("POST")),
        (None, false)
    );
    assert!(top_level_method_conflict(Some("GET"), Some("POST")));
    assert!(!top_level_method_conflict(Some("GET"), Some("GET")));
    assert_eq!(
        resolve_top_level_method(Some("GET"), Some("GET")),
        (Some("GET".into()), true)
    );
    assert_eq!(
        resolve_top_level_method(None, Some("get")),
        (Some("GET".into()), true)
    );
    assert_eq!(
        resolve_top_level_method(None, Some("POST")),
        (Some("POST".into()), true)
    );
    assert_eq!(resolve_top_level_method(None, None), (None, false));
    assert_eq!(
        resolve_top_level_method(Some("UNKNOWN"), None),
        (None, false)
    );
    assert_eq!(
        resolve_top_level_method(Some("  "), Some("UNKNOWN")),
        (None, false)
    );
    assert_eq!(normalize_http_method(" post "), Some("POST".into()));
}

#[test]
fn gate_rejects_old_id_after_retired_tombstone_bound_is_exceeded() {
    let mut gate = NavigationGate::new(1);
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.accept_commit(1, Some(1)).is_some());
    for id in 2..=70u64 {
        assert!(gate.admit_start(1, id, url(B)));
        assert!(gate.accept_commit(1, Some(id)).is_some());
    }
    // The bounded retired list no longer contains id 1, but monotonic identity
    // still refuses to re-admit the old object as a new navigation.
    assert!(!gate.admit_start(1, 1, url(A)));
    assert!(!gate.finish_issue(1, 1, url(A)));
    assert!(gate.admit_start(1, 71, url(A)));
}

#[test]
fn policy_rejection_and_displayable_response_decisions_are_separate() {
    assert!(policy_rejection_preserves_provisional(true));
    assert!(!policy_rejection_preserves_provisional(false));
    assert!(!response_requires_download_attribution(true, false, true));
    assert!(!response_requires_download_attribution(true, true, false));
    assert!(response_requires_download_attribution(true, false, false));
    assert!(!response_requires_download_attribution(false, false, true));
    assert!(response_requires_download_attribution(false, false, false));
}

#[test]
fn checked_begin_issue_distinguishes_no_previous_from_failure() {
    let mut gate = NavigationGate::new(1);
    let previous = gate.begin_issue_checked(1).expect("issue with no previous");
    assert!(previous.is_none());
    assert!(gate.admit_start(1, 1, url(A)));
    assert!(gate.finish_issue(1, 1, url(A)));
    assert!(gate.is_retired(1) == false || gate.active_id() == Some(1));
    let mut saturated = NavigationGate::new(1);
    saturated.saturate();
    assert!(saturated.begin_issue_checked(1).is_err());
}

#[test]
fn native_identity_capacity_is_visible_before_unadmitted_load() {
    let mut table = NavigationIdTable::default();
    for address in 1..=MAX_TRACKED_NAVIGATIONS as u64 {
        assert!(table.can_register_new());
        assert_eq!(
            table.register(address).kind,
            NavigationRegistrationKind::New
        );
    }
    assert!(!table.can_register_new());
    assert!(!table.is_saturated());
    assert_eq!(table.register(1).kind, NavigationRegistrationKind::Existing);
    assert_eq!(
        table.register(999).kind,
        NavigationRegistrationKind::Saturated
    );
    assert!(NavigationIdTable::default().can_register_new());
}
