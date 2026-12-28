use super::{transfer::second, *};
use crate::viewer::local_html::owner::exit::{Delivery, Round};

fn accept(f: &Fixture, mut request: Delivery, round: Round, lease: &Lease) -> Vec<Version> {
    assert_eq!(request.label, lease.label);
    let notice = &request.notice;
    let claim = f.owner.claim_exit(lease, notice).unwrap();
    request.claimed.try_recv().unwrap();
    assert_eq!(claim.operation_id, "exit-1");
    assert_eq!(claim.round, round);
    assert!(f.owner.claim_exit(lease, notice).is_err());
    f.owner.answer_exit(lease, notice, true).unwrap();
    assert!(request.response.try_recv().unwrap());
    assert!(f.owner.answer_exit(lease, notice, true).is_err());
    claim.documents
}

#[test]
fn a_receipt_requires_the_challenged_instance_and_cannot_approve_another_round() {
    let f = Fixture::new();
    let original = f.open();
    assert_eq!(
        f.owner.ensure_unguarded_safe().unwrap_err(),
        "browser-exit-approval-required"
    );
    assert!(f.owner.check_exit(None).is_err());
    assert!(f.owner.check_exit(Some("forged")).is_err());
    let review = f.owner.review_exit("exit-1").unwrap();
    assert!(f.owner.review_exit("exit-1").is_err());
    let request = review.requests.into_iter().next().unwrap();
    let notice = request.notice.clone();
    assert!(f.owner.claim_exit(&f.second, &notice).is_err());
    assert!(f.owner.answer_exit(&f.main, &notice, true).is_err());
    let forged = Lease {
        label: "main".into(),
        instance: "new".into(),
    };
    assert!(f.owner.claim_exit(&forged, &notice).is_err());
    assert!(f.owner.claim_exit(&f.main, "unrelated").is_err());
    assert!(f.owner.verify_exit("exit-1", Round::Review).is_err());
    assert!(f.owner.commit_exit("exit-1").is_err());
    let docs = accept(&f, request, Round::Review, &f.main);
    assert_eq!(
        docs,
        [Version {
            id: original.id.clone(),
            generation: original.generation
        }]
    );
    f.owner.verify_exit("exit-1", Round::Review).unwrap();
    assert!(f.owner.check_exit(Some("unrelated")).is_err());
    let requests = f.owner.check_exit(Some("exit-1")).unwrap().requests;
    assert!(f.owner.release_exit("exit-1", false).is_empty());
    assert!(f.owner.claim_exit(&f.main, &notice).is_err());
    assert!(f.owner.grant(&f.main, f.selection()).is_err());
    assert!(f.owner.attach("other").is_err());
    assert!(
        f.owner
            .close(&f.main, &original.id, original.generation)
            .is_err()
    );
    assert!(f.owner.commit_exit("exit-1").is_err());
    assert_eq!(
        accept(
            &f,
            requests.into_iter().next().unwrap(),
            Round::Check,
            &f.main
        ),
        docs
    );
    f.owner.verify_exit("exit-1", Round::Check).unwrap();
    let receipt = f
        .owner
        .commit_exit("exit-1")
        .unwrap()
        .requests
        .pop()
        .unwrap();
    assert!(f.owner.release_exit("exit-1", true).is_empty());
    assert_eq!(accept(&f, receipt, Round::Commit, &f.main), docs);
    assert!(f.owner.commit_exit("exit-1").is_err());
    assert!(f.owner.grant(&f.main, f.selection()).is_err());
}

#[test]
fn a_window_cannot_answer_for_another_or_commit_an_earlier_discard_after_a_veto() {
    let f = Fixture::new();
    let first = f.open();
    let other = second(&f);
    f.owner
        .move_document(&f.main, &f.second, &other.id, other.generation)
        .unwrap();
    let mut requests = f.owner.review_exit("exit-1").unwrap().requests.into_iter();
    let main = requests.next().unwrap();
    let child = requests.next().unwrap();
    let docs = accept(&f, main, Round::Review, &f.main);
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].id, first.id);
    assert!(f.owner.verify_exit("exit-1", Round::Review).is_err());
    let claim = f.owner.claim_exit(&f.second, &child.notice).unwrap();
    assert_eq!(claim.documents.len(), 1);
    assert_eq!(claim.documents[0].id, other.id);
    let json = serde_json::to_string(&claim).unwrap();
    for value in [
        &first.id,
        &other.path,
        &other.url,
        &other.token,
        &f.second.instance,
    ] {
        assert!(!json.contains(value));
    }
    assert!(f.owner.answer_exit(&f.main, &child.notice, true).is_err());
    f.owner
        .answer_exit(&f.second, &child.notice, false)
        .unwrap();
    assert!(f.owner.verify_exit("exit-1", Round::Review).is_err());
    assert!(f.owner.check_exit(Some("exit-1")).is_err());
    assert_eq!(f.owner.release_exit("exit-1", false).len(), 2);
    assert!(f.owner.review_exit("next").is_ok());
    assert!(f.owner.release_exit("exit-1", true).is_empty());
    assert_eq!(f.owner.release_exit("next", false).len(), 2);
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [first]);
    assert_eq!(f.owner.snapshot(&f.second).unwrap().len(), 1);
}

#[test]
fn replacing_a_document_or_an_instance_after_approval_requires_a_new_review() {
    for action in ["reload", "new", "close", "move", "replace-window"] {
        let f = Fixture::new();
        let doc = f.open();
        let request = f
            .owner
            .review_exit("exit-1")
            .unwrap()
            .requests
            .pop()
            .unwrap();
        accept(&f, request, Round::Review, &f.main);
        match action {
            "reload" => {
                f.owner.reload(&f.main, &doc.id, doc.generation).unwrap();
            }
            "new" => {
                second(&f);
            }
            "close" => f.owner.close(&f.main, &doc.id, doc.generation).unwrap(),
            "move" => {
                f.owner
                    .move_document(&f.main, &f.second, &doc.id, doc.generation)
                    .unwrap();
            }
            _ => {
                f.owner.detach(&f.main);
                assert_ne!(f.main, f.owner.attach("main").unwrap());
            }
        }
        assert!(
            f.owner.verify_exit("exit-1", Round::Review).is_err(),
            "{action}"
        );
        assert!(f.owner.check_exit(Some("exit-1")).is_err(), "{action}");
        assert_eq!(f.owner.release_exit("exit-1", false), ["main"]);
    }
}

#[test]
fn failed_teardown_unfreezes_without_retiring_the_live_document() {
    let f = Fixture::new();
    let doc = f.open();
    let review = f
        .owner
        .review_exit("exit-1")
        .unwrap()
        .requests
        .pop()
        .unwrap();
    accept(&f, review, Round::Review, &f.main);
    let check = f
        .owner
        .check_exit(Some("exit-1"))
        .unwrap()
        .requests
        .pop()
        .unwrap();
    accept(&f, check, Round::Check, &f.main);
    assert_eq!(f.owner.release_exit("exit-1", true), ["main"]);
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [doc.clone()]);
    assert!(f.owner.commit_exit("exit-1").is_err());
    assert!(f.owner.reload(&f.main, &doc.id, doc.generation).is_ok());
}

#[test]
fn a_first_open_cannot_slip_past_an_empty_unguarded_restart() {
    let f = Fixture::new();
    let grant = f.grant(&f.main);
    f.owner.ensure_unguarded_safe().unwrap();
    let empty = f.owner.check_exit(None).unwrap();
    assert!(empty.requests.is_empty());
    f.owner
        .verify_exit(&empty.operation_id, Round::Check)
        .unwrap();
    assert!(f.owner.open(&f.main, &grant, "request").is_err());
    assert!(f.owner.check_exit(None).is_err());
    f.owner.release_exit(&empty.operation_id, true);
    f.owner.open(&f.main, &grant, "request").unwrap();
}

#[test]
fn unanswered_or_lost_challenges_never_count_as_approval() {
    let f = Fixture::new();
    f.open();
    let pending = f
        .owner
        .review_exit("exit-1")
        .unwrap()
        .requests
        .pop()
        .unwrap();
    drop(pending.claimed);
    assert!(f.owner.claim_exit(&f.main, &pending.notice).is_err());
    assert!(f.owner.answer_exit(&f.main, &pending.notice, true).is_err());
    assert!(f.owner.verify_exit("exit-1", Round::Review).is_err());
    f.owner.release_exit("exit-1", false);
    let pending = f
        .owner
        .review_exit("exit-2")
        .unwrap()
        .requests
        .pop()
        .unwrap();
    f.owner.claim_exit(&f.main, &pending.notice).unwrap();
    drop(pending.response);
    assert!(f.owner.answer_exit(&f.main, &pending.notice, true).is_err());
    assert!(f.owner.verify_exit("exit-2", Round::Review).is_err());
    f.owner.release_exit("exit-2", false);
    let pending = f
        .owner
        .review_exit("exit-3")
        .unwrap()
        .requests
        .pop()
        .unwrap();
    f.owner.set_locked(true);
    f.owner.set_locked(false);
    let main = f.owner.attach("main").unwrap();
    assert!(f.owner.claim_exit(&main, &pending.notice).is_err());
    assert!(f.owner.verify_exit("exit-3", Round::Review).is_err());
}
