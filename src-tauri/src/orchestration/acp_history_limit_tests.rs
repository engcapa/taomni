//! Bound the complete original list. The limit does not reset when some
//! objects finish, and a same-size substitution is never a removal.
use super::*;

fn announce(id: &str) -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":id,"capabilities":{"cancel":{}}})
}

fn complete(id: &str) -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":id,"exitStatus":{"exitCode":3}})
}

fn held(list: &[String]) -> Value {
    let mut view = ended();
    view["background"] = json!(
        list.iter()
            .map(|id| json!({"type":"terminal","terminalId":id}))
            .collect::<Vec<_>>()
    );
    view
}

#[test]
fn r441_up_to_thirty_one_independent_removals_preserve_one_active_terminal() {
    for n in [2, 32, 33] {
        let mut old = started(true);
        let list = (0..n).map(|i| format!("t-{i}")).collect::<Vec<_>>();
        for name in &list {
            send(&mut old, ROOT, announce(name)).unwrap();
        }
        send(&mut old, ROOT, held(&list)).unwrap();
        old.drain();
        let mut wire = vec![(ROOT, user(MSG))];
        for (index, name) in list.iter().enumerate().take(n - 1) {
            send(&mut old, ROOT, complete(name)).unwrap();
            send(&mut old, ROOT, held(&list[index + 1..])).unwrap();
            assert!(
                matches!(old.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(info)}] if info.terminals as usize==n-index-1)
            );
            wire.push((ROOT, announce(name)));
            wire.push((ROOT, complete(name)));
        }
        if n > 32 {
            old.retain_running();
            old.disconnect();
            assert!(old.lost_background().is_none());
            continue;
        }
        let proof = disconnect(&mut old);
        assert_eq!(proof.prior_activity().len(), n - 1);
        let mut next = begin(&proof);
        let survivor = &list[n - 1];
        wire.extend([
            (ROOT, marker()),
            (ROOT, announce(survivor)),
            (ROOT, held(&list[n - 1..])),
        ]);
        replay(&mut next, wire).unwrap();
        next.drain();
        assert!(next.matches_replacement(Some(&proof)));
        assert_eq!(next.recovered_history().unwrap().terminals as usize, n - 1);
        let view = next.inspect("owner".into(), 100).unwrap();
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        let target = next
            .select(view["review"].as_str().unwrap(), 1, "owner", 102)
            .unwrap();
        assert_eq!(
            target.params["terminalId"].as_str(),
            Some(survivor.as_str())
        );
        send(&mut next, ROOT, complete(survivor)).unwrap();
        assert!(next.drain().is_empty());
        send(&mut next, ROOT, ended()).unwrap();
        assert!(matches!(
            next.drain().as_slice(),
            [
                AdapterEvent::AcpBackground { activity: None },
                AdapterEvent::ForegroundEnded { .. }
            ]
        ));
        assert!(next.recovered_history().is_none());
    }
}

#[test]
fn r441_an_object_never_on_a_witnessed_list_cannot_be_added_as_a_completed_item() {
    for order in [
        "before-activation",
        "before-first-list",
        "after-list",
        "reassigned",
    ] {
        let mut old = started(true);
        let a = "old";
        let b = "survivor";
        let both = [a.to_owned(), b.to_owned()];
        let lone = [b.to_owned()];
        send(&mut old, ROOT, announce(b)).unwrap();
        if order == "before-activation" {
            send(&mut old, ROOT, complete(a)).unwrap();
        }
        if order == "after-list" {
            send(&mut old, ROOT, held(&lone)).unwrap();
            old.drain();
        }
        send(&mut old, ROOT, announce(a)).unwrap();
        if order == "reassigned" {
            send(&mut old, ROOT, held(&both)).unwrap();
            old.drain();
            send(&mut old, ROOT, announce("extra")).unwrap();
        }
        send(&mut old, ROOT, complete(a)).unwrap();
        if order == "reassigned" {
            send(&mut old, ROOT, held(&["extra".into(), b.to_owned()])).unwrap();
        }
        send(&mut old, ROOT, held(&lone)).unwrap();
        old.drain();
        old.retain_running();
        old.disconnect();
        assert!(old.lost_message().is_none(), "{order}");
    }
}

#[test]
fn r441_history_recovery_of_a_resident_turn_requires_the_ordered_prior_message_chain() {
    let proof = disconnect(&mut retained());
    for prior in ["prior", "wrong"] {
        let mut next = State::default();
        next.enable_background_history();
        next.expect_ordered(MSG, &[super::super::super::mark("prior")])
            .unwrap();
        next.expect_background(proof.clone()).unwrap();
        next.begin(
            9,
            "session/resume",
            &json!({"sessionId":ROOT,"replayFrom":{"type":"start"},"mcpServers":[]}),
            None,
        )
        .unwrap();
        let mut wire = vec![(ROOT, user(prior))];
        wire.extend(replay_frames());
        assert_eq!(replay(&mut next, wire).is_ok(), prior == "prior");
        next.drain();
        assert_eq!(next.matches_replacement(Some(&proof)), prior == "prior");
    }
}
