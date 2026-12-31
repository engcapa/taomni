use super::*;

fn offered(f: &Fixture) -> (Preview, String) {
    let first = f.open();
    let grant = f.grant(&f.second);
    let reply = f.owner.open(&f.second, &grant, "request").unwrap();
    assert_eq!(
        reply,
        Opened::Elsewhere {
            document_id: first.id.clone(),
            owner: "main".into()
        }
    );
    let wire = serde_json::to_string(&reply).unwrap();
    for private in [
        &first.token,
        &first.url,
        &first.path,
        &grant,
        &f.main.instance,
    ] {
        assert!(!wire.contains(private));
    }
    (first, grant)
}

#[tokio::test]
async fn only_the_original_requester_and_target_can_complete_a_focus_notice_once() {
    let f = Fixture::new();
    let (doc, id) = offered(&f);
    assert!(f.owner.begin_focus(&f.main, &id, "request").is_err());
    assert!(f.owner.begin_focus(&f.second, &id, "other").is_err());
    let route = f.owner.begin_focus(&f.second, &id, "request").unwrap();
    assert_eq!(route.target, "main");
    assert_ne!(route.notice, id);
    assert!(f.owner.begin_focus(&f.second, &id, "request").is_err());
    f.owner.cancel_focus(&f.main, &id, "request").unwrap();
    f.owner.cancel_focus(&f.second, &id, "other").unwrap();
    assert!(
        f.owner
            .accept_focus(&f.second, &route.notice, || panic!())
            .is_err()
    );
    assert!(f.owner.accept_focus(&f.main, &id, || panic!()).is_err());
    let accepted = f
        .owner
        .accept_focus(&f.main, &route.notice, || {
            // The native focus callback can synchronously re-enter the owner.
            assert!(
                f.owner
                    .accept_focus(&f.main, &route.notice, || panic!())
                    .is_err()
            );
            true
        })
        .unwrap();
    assert_eq!(accepted, doc);
    assert!(
        f.owner
            .accept_focus(&f.main, &route.notice, || panic!())
            .is_err()
    );
    let ack = route.wait().await.unwrap();
    assert_eq!(ack.id, doc.id);
    assert_eq!(ack.generation, doc.generation);
    let wire = serde_json::to_value(ack).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 2);
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
    assert!(f.owner.begin_focus(&f.second, &id, "request").is_err());
}

#[tokio::test]
async fn missing_receivers_reloads_and_explicit_cancellation_do_not_activate_a_tab() {
    for operation in [
        "cancel", "drop", "move", "close", "reload", "replace", "lock", "failure",
    ] {
        let f = Fixture::new();
        let (doc, id) = offered(&f);
        let route = f.owner.begin_focus(&f.second, &id, "request").unwrap();
        let notice = route.notice.clone();
        match operation {
            "cancel" => f.owner.cancel_focus(&f.second, &id, "request").unwrap(),
            "drop" => {
                drop(route);
                assert!(f.owner.accept_focus(&f.main, &notice, || panic!()).is_err());
                assert!(f.owner.begin_focus(&f.second, &id, "request").is_err());
                continue;
            }
            "move" => {
                f.owner
                    .move_document(&f.main, &f.second, &doc.id, doc.generation)
                    .unwrap();
            }
            "close" => f.owner.close(&f.main, &doc.id, doc.generation).unwrap(),
            "reload" => {
                f.owner.reload(&f.main, &doc.id, doc.generation).unwrap();
            }
            "replace" => {
                f.owner.detach(&f.second);
                assert_ne!(f.owner.attach(&f.second.label).unwrap(), f.second);
            }
            "lock" => f.owner.set_locked(true),
            "failure" => {
                assert!(f.owner.accept_focus(&f.main, &notice, || false).is_err());
            }
            _ => unreachable!(),
        }
        assert!(f.owner.accept_focus(&f.main, &notice, || panic!()).is_err());
        assert!(
            tokio::time::timeout(Duration::from_millis(200), route.wait())
                .await
                .unwrap()
                .is_err()
        );
    }
}

#[tokio::test]
async fn no_receipt_if_the_owner_changes_during_the_os_focus_call() {
    let f = Fixture::new();
    let (doc, id) = offered(&f);
    let route = f.owner.begin_focus(&f.second, &id, "request").unwrap();
    assert!(
        f.owner
            .accept_focus(&f.main, &route.notice, || {
                f.owner.reload(&f.main, &doc.id, doc.generation).unwrap();
                true
            })
            .is_err()
    );
    assert!(route.wait().await.is_err());
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
}
