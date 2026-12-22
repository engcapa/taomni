use super::*;
fn r(cap: &str, id: &str, req: &str) -> Request {
    Request {
        key: Key {
            module: "taomni-plugin-mail".into(),
            capability: cap.into(),
            identity: id.into(),
        },
        version: "1.0".into(),
        generation: "profile-A".into(),
        caller: "plugin-mail".into(),
        request_id: req.into(),
        resource: "registered-copy-A".into(),
    }
}
fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|v| v.to_string()).collect()
}
#[test]
fn existing_is_an_explicit_set_and_upgrades_keep_only_the_original_capabilities() {
    let mut b = Book::default();
    let mut d = Ledger::default();
    let active = ids(&["idn-a", "idn-b"]);
    let expanded = ids(&["idn-a", "idn-b", "idn-c"]);
    let a = r("read-copy", "idn-a", "one");
    assert_eq!(
        b.begin(&d, a.clone(), &active, "p1".into(), 1),
        Ok(Admission::Review("p1".into()))
    );
    assert!(b.take("p1", &a, &active, 2).is_err());
    b.approve(
        &mut d,
        "p1",
        Duration::Persistent,
        Extent::Existing,
        &expanded,
        3,
    )
    .unwrap();
    b.take("p1", &a, &expanded, 4).unwrap();
    let roundtrip: Ledger = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    for (i, cap, want) in [
        ("idn-a", "read-copy", true),
        ("idn-b", "read-copy", true),
        ("idn-c", "read-copy", false),
        ("idn-a", "new-capability", false),
    ] {
        let mut fresh = Book::default();
        let mut q = r(cap, i, "next");
        q.version = "2.1".into();
        let got = fresh
            .begin(&roundtrip, q, &expanded, "p".into(), 9)
            .unwrap();
        assert_eq!(matches!(got, Admission::Ready(_)), want);
    }
    assert_eq!(d.grants.len(), 2);
    assert!(d.grants.iter().all(|g| g.version_at_grant == "1.0"));
}
#[test]
fn revoke_rechecks_before_delivery_and_leaves_other_identity_authority() {
    let mut b = Book::default();
    let mut d = Ledger::default();
    let active = ids(&["idn-a", "idn-b"]);
    let a = r("read", "idn-a", "one");
    b.begin(&d, a.clone(), &active, "pending".into(), 0)
        .unwrap();
    b.approve(
        &mut d,
        "pending",
        Duration::Persistent,
        Extent::Existing,
        &active,
        1,
    )
    .unwrap();
    b.revoke(&mut d, &a.key).unwrap();
    assert!(b.take("pending", &a, &active, 2).is_err());
    assert_eq!(
        b.begin(&d, r("read", "idn-b", "two"), &active, "two".into(), 3),
        Ok(Admission::Ready("two".into()))
    );
    assert!(matches!(
        b.begin(&d, r("read", "idn-a", "three"), &active, "three".into(), 3),
        Ok(Admission::Review(_))
    ));
}
#[test]
fn sessions_once_replay_expiration_cancellation_and_context_are_independent() {
    let mut b = Book::default();
    let mut d = Ledger::default();
    let active = ids(&["idn-a", "idn-b"]);
    let a = r("read", "idn-a", "one");
    b.begin(&d, a.clone(), &active, "once".into(), 0).unwrap();
    assert_eq!(
        b.begin(&d, a.clone(), &active, "dup".into(), 0),
        Ok(Admission::Pending)
    );
    let mut wrong = a.clone();
    wrong.resource = "other".into();
    assert!(
        b.begin(&d, wrong.clone(), &active, "conflict".into(), 0)
            .is_err()
    );
    assert!(
        b.approve(&mut d, "once", Duration::Once, Extent::Existing, &active, 1)
            .is_err()
    );
    b.approve(&mut d, "once", Duration::Once, Extent::Current, &active, 1)
        .unwrap();
    assert!(b.take("once", &wrong, &active, 1).is_err());
    b.take("once", &a, &active, 1).unwrap();
    assert!(b.take("once", &a, &active, 1).is_err());
    assert!(d.grants.is_empty());
    assert_eq!(
        b.begin(&d, a, &active, "again".into(), 1),
        Ok(Admission::Consumed)
    );
    let session = r("read", "idn-a", "session");
    b.begin(&d, session.clone(), &active, "session".into(), 1)
        .unwrap();
    b.approve(
        &mut d,
        "session",
        Duration::Session,
        Extent::Current,
        &active,
        2,
    )
    .unwrap();
    b.take("session", &session, &active, 2).unwrap();
    assert!(d.grants.is_empty());
    assert_eq!(b.session_rows(3).len(), 1);
    assert!(b.session_rows(SESSION_MS + 3).is_empty());
    let canceled = r("extra", "idn-b", "blocked");
    b.begin(&d, canceled.clone(), &active, "cancel".into(), 4)
        .unwrap();
    b.deny("cancel", 5);
    assert!(b.take("cancel", &canceled, &active, 5).is_err());
    for non in ["priv-abcd", "remote-A", "*"] {
        assert!(
            b.begin(&d, r("read", non, "invalid"), &ids(&[non]), "t".into(), 10)
                .is_err()
        );
    }
    let exp = r("more", "idn-b", "expires");
    b.begin(&d, exp.clone(), &active, "late".into(), 10)
        .unwrap();
    assert!(
        b.approve(
            &mut d,
            "late",
            Duration::Persistent,
            Extent::Existing,
            &active,
            REVIEW_MS + 10
        )
        .is_err()
    );
}
