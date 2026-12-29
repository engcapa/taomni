use super::*;

fn caller() -> Admission {
    Admission {
        label: "main".into(),
        generation: "profile:3".into(),
        module_id: None,
        activation: None,
        tab: None,
    }
}

fn proposal() -> Proposal {
    Proposal {
        href: "https://Example.test:443/a?q=1#f".into(),
        request_id: "origin-1".into(),
        source: "markdown".into(),
        target: Target::Default,
    }
}

fn choice() -> Preference {
    Preference {
        target: Link::Ask,
        revision: "choice:1".into(),
        warning: false,
    }
}

#[test]
fn offline_consent_can_only_submit_an_explicit_destination() {
    let book = Ledger::default();
    let mut request = proposal();
    request.source = "browser-local".into();
    let mut saved = choice();
    saved.target = Link::System;
    assert_eq!(
        book.prepare(request, caller(), Some(saved), Instant::now())
            .unwrap_err(),
        DENIED
    );
    let explicit = Proposal {
        source: "browser-local".into(),
        target: Target::System,
        ..proposal()
    };
    assert_eq!(
        book.prepare(explicit, caller(), None, Instant::now())
            .unwrap()
            .target,
        Link::System
    );
}

#[test]
fn a_reused_label_has_no_authority_in_the_replacement_webview() {
    let mut table = ResourceTable::default();
    let lease = WindowLease::acquire(&mut table);
    let same = WindowLease::acquire(&mut table);
    assert!(lease.live(&table));
    assert!(Arc::ptr_eq(&lease.ledger, &same.ledger));
    let now = Instant::now();
    let offer = lease
        .ledger
        .prepare(proposal(), caller(), Some(choice()), now)
        .unwrap();
    assert_eq!(offer.href, "https://example.test/a?q=1#f");
    let mut replacement = ResourceTable::default();
    let fresh = WindowLease::acquire(&mut replacement);
    assert!(!lease.live(&replacement));
    assert!(fresh.ledger.take(&offer.token, now).is_err());
    table.close(lease.id).unwrap();
    assert!(!lease.live(&table));
}

#[test]
fn only_the_exact_current_actor_preference_generation_and_expiry_can_authorize() {
    let now = Instant::now();
    let book = Ledger::default();
    let offer = book
        .prepare(proposal(), caller(), Some(choice()), now)
        .unwrap();
    let ticket = book.take(&offer.token, now).unwrap();
    assert!(ticket.authorize(&caller(), Some(&choice()), now).is_ok());
    for wrong in [
        Admission {
            label: "terminal-1".into(),
            ..caller()
        },
        Admission {
            generation: "profile:4".into(),
            ..caller()
        },
        Admission {
            module_id: Some("taomni-plugin-mail".into()),
            ..caller()
        },
    ] {
        assert_eq!(ticket.authorize(&wrong, Some(&choice()), now), Err(STALE));
    }
    let changed = Preference {
        revision: "choice:2".into(),
        ..choice()
    };
    assert_eq!(ticket.authorize(&caller(), Some(&changed), now), Err(STALE));
    assert_eq!(ticket.authorize(&caller(), None, now), Err(STALE));
    assert_eq!(
        ticket.authorize(&caller(), Some(&choice()), now + LIFETIME),
        Err(STALE)
    );
    assert!(book.take(&offer.token, now).is_err());
}

#[test]
fn an_identical_replacement_tab_cannot_complete_an_earlier_request() {
    let tab = || {
        Arc::new(super::super::detached::LinkTab {
            slug: "hello-plugin".into(),
            kind: "hello-plugin".into(),
        })
    };
    let proof: Arc<dyn Send + Sync> = Arc::new(5);
    let make = |owner| Admission {
        module_id: Some("taomni-plugin-hello-plugin".into()),
        activation: Some(proof.clone()),
        tab: owner,
        ..caller()
    };
    let first = tab();
    let original = make(Some(first.clone()));
    assert!(original.matches(&make(Some(first))));
    assert!(!original.matches(&make(Some(tab()))));
    assert!(!original.matches(&make(None)));
}

#[test]
fn a_same_name_reenabled_module_cannot_reuse_the_previous_signed_actor() {
    let now = Instant::now();
    let book = Ledger::default();
    let make = |proof| Admission {
        module_id: Some("taomni-plugin-mail".into()),
        activation: Some(proof),
        ..caller()
    };
    let activation: Arc<dyn Send + Sync> = Arc::new(1);
    let offer = book
        .prepare(proposal(), make(activation.clone()), Some(choice()), now)
        .unwrap();
    let ticket = book.take(&offer.token, now).unwrap();
    assert!(
        ticket
            .authorize(&make(activation), Some(&choice()), now)
            .is_ok()
    );
    assert_eq!(
        ticket.authorize(&make(Arc::new(1)), Some(&choice()), now),
        Err(STALE)
    );
}

#[test]
fn concurrent_replay_is_blocked_until_completion_and_failed_dispatch_can_retry() {
    let now = Instant::now();
    let book = Ledger::default();
    let start = |at| book.prepare(proposal(), caller(), Some(choice()), at);
    let first = start(now).unwrap();
    assert!(start(now).is_err());
    let ticket = book.take(&first.token, now).unwrap();
    assert!(start(now + REPLAY).is_err());
    book.finish(&ticket.request_id, false, now + REPLAY);
    let next = start(now + REPLAY).unwrap();
    assert_ne!(next.token, first.token);
    assert!(book.take(&first.token, now + REPLAY).is_err());
    let ticket = book.take(&next.token, now + REPLAY).unwrap();
    book.finish(&ticket.request_id, true, now + REPLAY);
    assert!(start(now + REPLAY).is_err());
    assert!(start(now + REPLAY + REPLAY).is_ok());
}

#[test]
fn non_web_input_never_creates_a_ticket_and_plugin_targets_stay_unavailable() {
    let now = Instant::now();
    let book = Ledger::default();
    for href in [
        "https:missing",
        "file:///C:/file",
        "mailto:qa@example.test",
        "https://tauri.localhost/",
        "https://u:secret@example.test/",
        "https://exa\nmple.test/",
        "data:text/html,ok",
    ] {
        let result = book.prepare(
            Proposal {
                href: href.into(),
                ..proposal()
            },
            caller(),
            Some(choice()),
            now,
        );
        assert_eq!(result.unwrap_err(), DENIED);
    }
    let override_link = Proposal {
        target: Target::Plugin,
        ..proposal()
    };
    let offer = book.prepare(override_link, caller(), None, now).unwrap();
    assert_eq!(offer.target, Link::Plugin);
    assert!(book.take(&offer.token, now + LIFETIME).is_err());
    assert!(serde_json::from_str::<Action>(r#""plugin""#).is_err());
}
