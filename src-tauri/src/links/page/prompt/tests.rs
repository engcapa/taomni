use super::*;
use taomni_browser_routing::launch::{Review, VERSION};
use uuid::Uuid;

fn normal() -> Proposal {
    Proposal {
        review: Review {
            version: VERSION,
            launch_id: Uuid::new_v4(),
            package_digest: "f".repeat(64),
            immediate: false,
        },
        route: RouteKind::NativeDirect,
        proxy_binding: None,
        ticket: Uuid::new_v4(),
        policy_revision: 3,
        route_revision: 8,
        ask: true,
        reuse: None,
        diagnostic_blocked: None,
        identity_name: "Personal".into(),
    }
}

#[test]
fn only_a_separate_explicit_confirmation_enables_diagnostics() {
    let mut proposal = normal();
    for first in [Answer::Normal, Answer::Cancel, Answer::Diagnostic] {
        for second in [Answer::Normal, Answer::Cancel, Answer::Diagnostic] {
            let mut history = vec![];
            let answer = decide(&proposal, |confirmation| {
                history.push(confirmation);
                Ok(if confirmation { second } else { first })
            })
            .unwrap();
            assert_eq!(answer == Some(Mode::Normal), first == Answer::Normal);
            assert_eq!(
                answer == Some(Mode::Diagnostic),
                first == Answer::Diagnostic && second == Answer::Diagnostic
            );
            assert_eq!(
                history.len(),
                if first == Answer::Diagnostic { 2 } else { 1 }
            );
        }
    }
    proposal.ask = false;
    assert!(decide(&proposal, |_| panic!()).unwrap() == Some(Mode::Normal));
    proposal.review.immediate = true;
    assert!(
        decide(&proposal, |confirmation| {
            assert!(confirmation);
            Ok(Answer::Cancel)
        })
        .unwrap()
        .is_none()
    );
    proposal.route = RouteKind::AuthenticatedRelay;
    assert!(decide(&proposal, |_| panic!()).unwrap().is_none());
}

#[test]
fn cancel_is_first_for_every_language_and_route_and_auth_never_offers_diagnostics() {
    for language in [Language::En, Language::Zh] {
        let mut proposal = normal();
        for route in [
            RouteKind::NativeDirect,
            RouteKind::NativeProxy,
            RouteKind::AuthenticatedRelay,
        ] {
            proposal.route = route;
            for confirmation in [true, false] {
                let prompt = question(&proposal, language, confirmation);
                assert!(prompt.buttons[0].0 == Answer::Cancel);
                assert_eq!(
                    prompt.buttons.iter().any(|(a, _)| *a == Answer::Diagnostic),
                    route != RouteKind::AuthenticatedRelay
                );
                assert!(prompt.body.contains("IP"));
                assert!(!prompt.body.contains(&proposal.review.package_digest));
            }
        }
    }
}
