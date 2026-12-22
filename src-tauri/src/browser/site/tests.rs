use super::*;
use crate::browser::tests::harness::Harness;
#[test]
fn source_is_committed_origin_only_and_requires_current_foreground_lease_and_navigation() {
    let h = Harness::new();
    let m = h.open_main();
    let tab = {
        let mut i = h.service.lock();
        let g = i.session.group_mut(&m.group_id).unwrap();
        let t = g.tabs.first_mut().unwrap();
        t.kind = TabKind::Web;
        t.phase = TabPhase::Ready;
        t.nav_id = 4;
        t.nav_committed = true;
        t.pending_url = None;
        t.committed_url = Some("https://example.test:8443/owner?private=synthetic#fragment".into());
        t.id.clone()
    };
    let read = || h.service.site_info("main", &m.lease_id, m.epoch, &tab, 4);
    let info = read().unwrap();
    assert_eq!(info.origin.as_deref(), Some("https://example.test:8443"));
    assert_eq!(info.state, "https");
    assert_ne!(info.certificate.status, "verified");
    let encoded = serde_json::to_string(&info).unwrap();
    assert!(
        !encoded.contains("synthetic")
            && !encoded.contains("fragment")
            && !encoded.contains("/owner")
    );
    assert!(
        h.service
            .site_info("browser-wrong", &m.lease_id, m.epoch, &tab, 4)
            .is_err()
    );
    assert!(
        h.service
            .site_info("main", &m.lease_id, m.epoch, &tab, 3)
            .is_err()
    );
    {
        let mut i = h.service.lock();
        let t = &mut i.session.group_mut(&m.group_id).unwrap().tabs[0];
        t.pending_url = Some("https://next.test/".into());
        t.phase = TabPhase::Loading;
    }
    let pending = read().unwrap();
    assert_eq!(pending.origin, None);
    assert_eq!(pending.state, "pending");
    {
        let mut i = h.service.lock();
        let t = &mut i.session.group_mut(&m.group_id).unwrap().tabs[0];
        t.error = Some(BrowserError::new(ErrorCode::TlsFailed, false));
    }
    let denied = read().unwrap();
    assert_eq!(denied.origin, None);
    assert_eq!(denied.certificate.status, "rejected");
}
#[test]
fn certificate_text_is_bounded_display_metadata_not_a_transport_or_a_trust_override() {
    let c = CertificateFacts::new(
        "verified",
        Some("  Example fixture  ".into()),
        Some("invalid\u{202e}label".into()),
    );
    assert_eq!(c.subject.as_deref(), Some("Example fixture"));
    assert_eq!(c.issuer, None);
    assert!(
        CertificateFacts::new("not-exposed", None, Some("x".repeat(257)))
            .issuer
            .is_none()
    );
}
