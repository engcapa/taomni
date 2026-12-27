use super::*;
use crate::browser::{
    driver::DriverEvent,
    network::{EgressMode, ResolvedEgress},
    service::RouteState,
    tests::harness::Harness,
};
fn ready() -> (Harness, ActionCtx, String, u64) {
    let h = Harness::new();
    let m = h.open_main();
    let mut i = h.service.lock();
    i.route = RouteState::Ready(ResolvedEgress::direct(EgressMode::None));
    i.route_applied_version = i.network_version;
    i.site_clear_pending = false;
    let t = &mut i.session.group_mut(&m.group_id).unwrap().tabs[0];
    t.kind = TabKind::Web;
    t.view_ready = true;
    t.phase = TabPhase::Ready;
    t.nav_committed = true;
    t.nav_id = 8;
    t.pending_url = None;
    t.committed_url = Some("https://source.example/account?hidden-fixture".into());
    let id = t.id.clone();
    let epoch = t.view_epoch;
    drop(i);
    (
        h,
        ActionCtx {
            window: "main".into(),
            group_id: m.group_id,
            lease_id: m.lease_id,
            epoch: m.epoch,
        },
        id,
        epoch,
    )
}
fn ask(h: &Harness, request: &str, tab: &str, epoch: u64, origin: &str, kind: &str) {
    h.drive_from(
        Some(epoch),
        DriverEvent::SitePermission {
            tab_id: tab.into(),
            request: request.into(),
            window: "main".into(),
            origin: origin.into(),
            kind: kind.into(),
        },
    )
}
#[test]
fn native_deferrals_are_single_use_and_stale_owners_never_gain_durable_access() {
    let (h, ctx, tab, epoch) = ready();
    let s = &h.service;
    let origin = "https://source.example";
    ask(&h, "a", &tab, epoch, origin, "notifications");
    assert!(s.lock().site_requests.pending.contains_key("a"));
    let fake = ActionCtx {
        window: "browser-other".into(),
        group_id: ctx.group_id.clone(),
        lease_id: ctx.lease_id.clone(),
        epoch: ctx.epoch,
    };
    assert!(
        s.answer_site(&mut s.lock(), &fake, &tab, "a", Choice::AlwaysAllow)
            .is_err()
    );
    assert!(s.test.lock().unwrap().site_replies.is_empty());
    s.answer_site(&mut s.lock(), &ctx, &tab, "a", Choice::AllowOnce)
        .unwrap();
    assert!(
        s.answer_site(&mut s.lock(), &ctx, &tab, "a", Choice::AllowOnce)
            .is_err()
    );
    let k = Key::at(origin, Capability::Notifications).unwrap();
    assert_eq!(s.site_decision(&s.lock(), &k).unwrap(), None);
    ask(&h, "b", &tab, epoch, origin, "notifications");
    s.lock().network_version += 1;
    assert!(
        s.answer_site(&mut s.lock(), &ctx, &tab, "b", Choice::AlwaysAllow)
            .is_err()
    );
    assert_eq!(s.site_decision(&s.lock(), &k).unwrap(), None);
    assert_eq!(
        s.test.lock().unwrap().site_replies,
        vec![("a".into(), true), ("b".into(), false)]
    );
}
#[test]
fn request_origin_capability_and_existing_deny_are_independent_of_target_and_device() {
    let (h, ctx, tab, epoch) = ready();
    let s = &h.service;
    let origin = "https://source.example";
    ask(
        &h,
        "foreign",
        &tab,
        epoch,
        "https://other.example",
        "notifications",
    );
    ask(&h, "unknown", &tab, epoch, origin, "unrecognized");
    assert!(s.lock().site_requests.pending.is_empty());
    ask(&h, "c", &tab, epoch, origin, "notifications");
    s.answer_site(&mut s.lock(), &ctx, &tab, "c", Choice::AlwaysDeny)
        .unwrap();
    ask(&h, "d", &tab, epoch, origin, "notifications");
    assert!(s.lock().site_requests.pending.is_empty());
    ask(&h, "e", &tab, epoch, origin, "geolocation");
    assert!(s.lock().site_requests.pending.contains_key("e"));
    assert_eq!(
        s.test.lock().unwrap().site_replies,
        vec![
            ("foreign".into(), false),
            ("unknown".into(), false),
            ("c".into(), false),
            ("d".into(), false)
        ]
    );
}
