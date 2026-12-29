use super::*;

impl Fixture {
    fn local(&self, lease: &Lease) -> String {
        self.owner
            .grant(
                lease,
                Selection {
                    source: LocalSource::Local,
                    ..self.selection()
                },
            )
            .unwrap()
            .grant_id
    }
}

#[test]
fn no_owner_is_a_successful_consumption_and_never_a_published_slot() {
    let f = Fixture::new();
    let id = f.local(&f.main);
    assert!(f.owner.reuse(&f.main, &id, "other").is_err());
    assert!(f.owner.reuse(&f.second, &id, "request").is_err());
    let none = f.owner.reuse(&f.main, &id, "request").unwrap();
    assert_eq!(
        serde_json::to_string(&none).unwrap(),
        r#"{"kind":"unowned"}"#
    );
    assert!(f.owner.open(&f.main, &id, "request").is_err());
    assert!(f.owner.reuse(&f.main, &id, "request").is_err());
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
    assert!(f.owner.pending(&f.main).unwrap().is_empty());
    let wrong = f.grant(&f.main);
    assert_eq!(
        f.owner
            .reuse(&f.main, &wrong, "request")
            .unwrap_err()
            .detail,
        "local-selection-required"
    );
    assert!(f.owner.open(&f.main, &wrong, "request").is_err());
}

#[test]
fn revoked_or_replaced_selections_cannot_be_reported_as_unowned() {
    let f = Fixture::new();
    let id = f.local(&f.main);
    let grant = f.owner.consume(&f.main, &id, "request").unwrap();
    f.owner.scope.revoke_source(LocalSource::Local);
    assert!(f.owner.publish(&f.main, grant, OpenIntent::Reuse).is_err());
    let later = f.local(&f.main);
    fs::write(&f.path, "short").unwrap();
    assert!(f.owner.reuse(&f.main, &later, "request").is_err());
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
}

#[test]
fn reactivation_preserves_the_original_bearer_and_other_windows_only_get_focus_tickets() {
    let f = Fixture::new();
    let Opened::Opened { preview } = f.owner.open(&f.main, &f.local(&f.main), "request").unwrap()
    else {
        panic!("expected an initial local open");
    };
    let again = f
        .owner
        .reuse(&f.main, &f.local(&f.main), "request")
        .unwrap();
    assert_eq!(
        again,
        Opened::Reused {
            preview: preview.clone()
        }
    );
    let other = f
        .owner
        .reuse(&f.second, &f.local(&f.second), "request")
        .unwrap();
    assert_eq!(
        other,
        Opened::Elsewhere {
            document_id: preview.id.clone(),
            owner: f.main.label.clone()
        }
    );
    let payload = serde_json::to_string(&other).unwrap();
    assert!(!payload.contains(&preview.token) && !payload.contains("url"));
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
    let limited = f
        .owner
        .grant(
            &f.main,
            Selection {
                source: LocalSource::Local,
                read_only_reason: Some("other access"),
                ..f.selection()
            },
        )
        .unwrap();
    assert_eq!(
        f.owner
            .reuse(&f.main, &limited.grant_id, "request")
            .unwrap_err()
            .detail,
        "conflicting-read-only-grant"
    );
    fs::write(&f.path, "updated bytes").unwrap();
    assert_eq!(
        f.owner
            .reuse(&f.main, &f.local(&f.main), "request")
            .unwrap_err()
            .kind,
        PreviewAccessKind::SourceChanged
    );
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [preview]);
}
