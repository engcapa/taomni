use super::super::{OrchestrationService, Permission};
use super::*;
use crate::{
    orchestration::{
        contract::AuthenticatedPrincipal, domain_auth::dispatch_has_public_code_egress,
        store::OrchestrationStore,
    },
    plugin::{LifecycleState, PluginRecord},
};
use std::{cell::Cell, collections::VecDeque};
use taomni_mail_api::local_calendar::{MAX_ENTRIES, METHOD, MINUTE, Outcome, VERSION};

const NOW: i64 = 1_800_000_000_000;
const ACCOUNT: &str = "fixture-device";
const NAME: &str = "Local appointment";

fn event(n: usize) -> Event {
    Event {
        id: format!("efa6f805-b034-491e-8d71-{n:012}"),
        title: format!("{NAME} {n}"),
        start_ms: NOW + 30 * MINUTE,
        end_ms: NOW + 90 * MINUTE,
        offset_minutes: 345,
    }
}

fn input() -> Input {
    Input::Create {
        title: NAME.into(),
        start_ms: NOW + 30 * MINUTE,
        end_ms: NOW + 90 * MINUTE,
        offset_minutes: 345,
    }
}

fn record() -> PluginRecord {
    serde_json::from_value(json!({
        "manifest":serde_json::from_str::<Value>(include_str!("../../../../plugins/mail/module.json")).unwrap(),
        "state":"enabled","reason":null,"dataRetained":true
    })).unwrap()
}

#[test]
fn r576_calendar_requires_the_exact_local_mail_version_method_and_independent_grant() {
    let current = record();
    assert_eq!(current.manifest.version, VERSION);
    for action in [
        Action::DeviceList,
        Action::DeviceCreate,
        Action::DeviceRemove,
    ] {
        super::super::authority::validate(&current, action).unwrap();
        for n in 0..7 {
            let mut candidate = current.clone();
            match n {
                0 => candidate.manifest.version = "0.1.61".into(),
                1 => {
                    candidate.manifest.commands.remove(METHOD);
                }
                2 => candidate.manifest.version = "0.1.62-rc".into(),
                3 => candidate.manifest.entry.host = None,
                4 => candidate.state = LifecycleState::Disabled,
                5 => candidate.manifest.permissions.clear(),
                _ => {
                    candidate
                        .manifest
                        .commands
                        .remove(taomni_mail_api::IMAP_MAILBOX_OWNER);
                }
            }
            assert!(super::super::authority::validate(&candidate, action).is_err());
        }
    }
    let mut old = current;
    old.manifest.version = "0.1.61".into();
    old.manifest.commands.remove(METHOD);
    for action in [
        Action::Draft,
        Action::Calendar,
        Action::Contacts,
        Action::Subjects,
    ] {
        super::super::authority::validate(&old, action).unwrap();
    }
    let store = OrchestrationStore::open_in_memory("generation").unwrap();
    let mut permit = Permission::new(Action::DeviceRemove, 1, NOW + 1000);
    permit.authorize(&store, 1, NOW).unwrap();
    assert!(permit.authorize(&store, 1, NOW + 1000).is_err());
    assert!(permit.authorize(&store, 2, NOW).is_err());
    for label in ["other", "settings"] {
        let other = AuthenticatedPrincipal::desktop_human(label, NOW);
        assert!(dispatch_has_public_code_egress(&store, &other, &permit.grant).unwrap());
    }
    let mut worker = AuthenticatedPrincipal::desktop_human("main", NOW);
    worker.dispatch_id = Some("bound-dispatch".into());
    assert!(dispatch_has_public_code_egress(&store, &worker, &permit.grant).unwrap());
    permit.grant.actions.insert("calendar.create".into());
    assert!(permit.authorize(&store, 1, NOW).is_err());
    let mut code = Permission::new(Action::DeviceCreate, 1, NOW + 1000);
    code.grant.worktree_root = Some("/source".into());
    assert!(code.authorize(&store, 1, NOW).is_err());
}

#[test]
fn r576_personal_calendar_rejects_worker_fields_side_effects_offsets_and_stale_instants() {
    let body = json!({"mode":"create","title":NAME,"startMs":NOW+30*MINUTE,
        "endMs":NOW+90*MINUTE,"offsetMinutes":345});
    let command = |input: Value| {
        json!({"type":"deviceCalendar","request":{
            "type":"review","accountRef":"opaque","input":input
        }})
    };
    assert!(serde_json::from_value::<super::super::Command>(command(body.clone())).is_ok());
    for key in [
        "id",
        "eventRef",
        "invitation",
        "alarm",
        "recipient",
        "attendees",
        "location",
        "url",
        "calendar",
        "timeZone",
        "recurrence",
        "account",
        "command",
        "message",
        "dispatchId",
    ] {
        let mut extra = body.clone();
        extra[key] = json!("extra");
        assert!(
            serde_json::from_value::<super::super::Command>(command(extra)).is_err(),
            "{key}"
        );
    }
    for raw in [
        json!({"mode":"remove"}),
        json!({"mode":"recover","eventRef":"id"}),
        json!({"mode":"list","until":100}),
        json!({"mode":"create","title":"missing dates"}),
    ] {
        assert!(serde_json::from_value::<Input>(raw).is_err());
    }
    for (field, value) in [
        ("title", json!("token=abc123xyz")),
        ("title", json!("\u{202e}Other")),
        ("title", json!("https://example.test")),
        ("title", json!("名".repeat(65))),
        ("offsetMinutes", json!(-721)),
        ("offsetMinutes", json!(840 + 15)),
        ("offsetMinutes", json!(341)),
        ("startMs", json!(NOW - 1)),
        ("endMs", json!(i64::MAX)),
        ("endMs", json!(NOW + 30 * MINUTE)),
    ] {
        let mut changed = body.clone();
        changed[field] = value;
        let request = serde_json::from_value::<Input>(changed).unwrap();
        assert!(Decision::review(request, None, 1, NOW).is_err());
    }
    let operation = Decision::review(input(), None, 1, NOW).unwrap();
    assert_eq!(operation.action().name(), "calendar.create");
    let view = operation.preview();
    assert_eq!(view["event"]["offsetMinutes"], 345);
    assert!(view["event"].get("id").is_none());
    assert!(Decision::review(input(), None, 1, NOW + 30 * MINUTE).is_err());
    assert!(serde_json::from_value::<Action>(json!("calendar.create")).is_err());
    assert!(serde_json::from_value::<Action>(json!("calendar.local.remove")).is_err());
}

#[test]
fn r576_bounded_device_list_rejects_reordering_duplicate_ids_titles_and_untrusted_content() {
    let page = |events| evidence::entries(Outcome::Entries { events }, 1);
    let valid = page(vec![event(1), event(2)]).unwrap();
    assert_eq!(valid.len(), 2);
    assert_ne!(valid[0].key, valid[1].key);
    assert_ne!(valid[0].key, valid[0].event.id);
    assert_ne!(page(vec![event(1)]).unwrap()[0].key, valid[0].key);
    assert!(page(vec![event(2), event(1)]).is_err());
    let mut other = event(2);
    other.title = event(1).title.clone();
    assert!(page(vec![event(1), other]).is_err());
    assert!(page(vec![event(1), event(1)]).is_err());
    let mut foreign = event(1);
    foreign.title = "token=abc123xyz".into();
    assert!(page(vec![foreign]).is_err());
    assert_eq!(
        page((0..MAX_ENTRIES).map(event).collect()).unwrap().len(),
        MAX_ENTRIES
    );
    assert!(page((0..=MAX_ENTRIES).map(event).collect()).is_err());
    assert!(evidence::entries(Outcome::Missing {}, 1).is_err());
}

fn read(event: &Event) -> Outcome {
    Outcome::Found {
        event: event.clone(),
    }
}
fn write(event: &Event) -> Outcome {
    Outcome::Created {
        event: event.clone(),
    }
}
fn removed(event: &Event) -> Outcome {
    Outcome::Removed {
        id: event.id.clone(),
    }
}

#[test]
fn r576_creation_and_removal_require_original_record_receipt_and_fresh_postcondition() {
    let sample = event(7);
    let other = event(8);
    for (effect, replies, status) in [
        (
            Effect::Create,
            [Outcome::Missing {}, write(&sample), read(&sample)],
            Status::Created,
        ),
        (
            Effect::Remove,
            [read(&sample), removed(&sample), Outcome::Missing {}],
            Status::Removed,
        ),
    ] {
        let p = Pending::new(ACCOUNT, &sample, effect);
        let mut s = OrchestrationStore::open_in_memory("profile").unwrap();
        let mut sequence = VecDeque::from(replies);
        let calls = Cell::new(0);
        let result = evidence::perform(
            ACCOUNT,
            &sample,
            &p,
            || journal::prepare(&mut s, ACCOUNT, &p),
            |cmd| {
                let index = calls.get();
                calls.set(index + 1);
                if index != 1 {
                    assert!(matches!(cmd,Rpc::Get{id} if id==sample.id));
                } else if effect == Effect::Create {
                    assert!(matches!(cmd,Rpc::Create{event} if event==sample));
                } else {
                    assert!(matches!(cmd,Rpc::Remove{event} if event==sample));
                }
                Ok(sequence.pop_front().unwrap())
            },
        )
        .unwrap();
        assert!(status == result);
        assert_eq!(calls.get(), 3);
        journal::finish(&mut s, ACCOUNT, &p, status).unwrap();
        assert!(journal::pending(&s, ACCOUNT).unwrap().is_none());
        assert!(journal::finish(&mut s, ACCOUNT, &p, status).is_err());
        let wrong = if effect == Effect::Create {
            read(&sample)
        } else {
            Outcome::Missing {}
        };
        assert!(
            evidence::perform(
                ACCOUNT,
                &sample,
                &p,
                || panic!("must not change"),
                |_| Ok(wrong.clone())
            )
            .is_err()
        );
    }
    let p = Pending::new(ACCOUNT, &sample, Effect::Create);
    for responses in [
        vec![Outcome::Missing {}, write(&other)],
        vec![Outcome::Missing {}, write(&sample), read(&other)],
        vec![Outcome::Missing {}, removed(&sample)],
        vec![Outcome::Missing {}, write(&sample), Outcome::Missing {}],
    ] {
        let mut responses = VecDeque::from(responses);
        assert!(
            evidence::perform(
                ACCOUNT,
                &sample,
                &p,
                || Ok(()),
                |_| Ok(responses.pop_front().unwrap())
            )
            .is_err()
        );
    }
    let d = Pending::new(ACCOUNT, &sample, Effect::Remove);
    let mut changed = sample.clone();
    changed.offset_minutes = 0;
    assert!(
        evidence::perform(
            ACCOUNT,
            &sample,
            &d,
            || panic!("changed offset"),
            |_| Ok(read(&changed))
        )
        .is_err()
    );
    assert!(evidence::perform("other", &sample, &d, || panic!(), |_| panic!()).is_err());
}

#[test]
fn r576_uncertain_operation_is_one_per_owner_and_recovery_never_writes_or_discloses_content() {
    let mut s = OrchestrationStore::open_in_memory("profile").unwrap();
    let sample = event(3);
    for effect in [Effect::Create, Effect::Remove] {
        let p = Pending::new(ACCOUNT, &sample, effect);
        let mut calls = 0;
        let interrupted = evidence::perform(
            ACCOUNT,
            &sample,
            &p,
            || journal::prepare(&mut s, ACCOUNT, &p),
            |cmd| {
                calls += 1;
                if cmd.writes() {
                    return Err(unavailable());
                }
                Ok(if effect == Effect::Create {
                    Outcome::Missing {}
                } else {
                    read(&sample)
                })
            },
        );
        assert!(interrupted.is_err() && calls == 2);
        assert!(journal::pending(&s, ACCOUNT).unwrap().as_ref() == Some(&p));
        assert!(journal::pending(&s, "other").unwrap().is_none());
        assert!(
            journal::prepare(&mut s, ACCOUNT, &Pending::new(ACCOUNT, &event(5), effect)).is_err()
        );
        assert!(Decision::review(input(), Some(p.clone()), 1, NOW).is_err());
        assert!(Decision::review(Input::List {}, Some(p.clone()), 1, NOW).is_err());
        assert!(Decision::review(Input::Recover {}, None, 1, NOW).is_err());
        assert!(Decision::review(Input::Recover {}, Some(p.clone()), 1, NOW).is_ok());
        let raw:String=s.conn.query_row(
            "SELECT args_hash||entity_ref||receipt_json||coalesce((SELECT group_concat(projection_json) FROM events),'')
             FROM idempotency_keys WHERE state='in_flight'",[],|r|r.get(0)
        ).unwrap();
        for private in [ACCOUNT, NAME, &sample.start_ms.to_string()] {
            assert!(!raw.contains(private));
        }
        let mut changed = sample.clone();
        changed.title = "Different".into();
        for (result, target) in [
            (read(&sample), Status::Present),
            (read(&changed), Status::Changed),
            (Outcome::Missing {}, Status::Missing),
        ] {
            let mut count = 0;
            let status = evidence::recover(ACCOUNT, &p, |cmd| {
                assert!(matches!(cmd,Rpc::Get{id} if id==sample.id));
                count += 1;
                Ok(result.clone())
            })
            .unwrap();
            assert!(status == target && count == 2);
        }
        let mut mixed = VecDeque::from([read(&sample), Outcome::Missing {}]);
        assert!(evidence::recover(ACCOUNT, &p, |_| Ok(mixed.pop_front().unwrap())).is_err());
        assert!(journal::finish(&mut s, "other", &p, Status::Present).is_err());
        journal::finish(&mut s, ACCOUNT, &p, Status::Present).unwrap();
        let retired:String=s.conn.query_row(
            "SELECT args_hash||coalesce(entity_ref,'')||receipt_json FROM idempotency_keys WHERE state='committed' LIMIT 1",
            [],|r|r.get(0)).unwrap();
        assert_eq!(retired, json!({"status":"present"}).to_string());
    }
}

#[test]
fn r576_calendar_audit_failure_rolls_back_reservation_and_vault_lock_preserves_ambiguity() {
    let owner = OrchestrationService::open_in_memory("generation").unwrap();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let permission = Permission::new(Action::DeviceCreate, epoch, now_ms() + 60_000);
    let p = Pending::new(ACCOUNT, &event(1), Effect::Create);
    let prepare = || {
        owner.commit_admitted(COMMAND, epoch, |s| {
            permission.authorize(s, epoch, now_ms())?;
            journal::prepare(s, ACCOUNT, &p)
        })
    };
    owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER fail_audit BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'fixture'); END;"
    ).unwrap();
    assert!(prepare().is_err());
    assert!(
        journal::pending(&*owner.store_guard().unwrap(), ACCOUNT)
            .unwrap()
            .is_none()
    );
    owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER fail_audit")
        .unwrap();
    prepare().unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(
        owner
            .commit_admitted(COMMAND, epoch, |s| journal::finish(
                s,
                ACCOUNT,
                &p,
                Status::Created
            ))
            .is_err()
    );
    assert!(
        journal::pending(&*owner.store_guard().unwrap(), ACCOUNT)
            .unwrap()
            .as_ref()
            == Some(&p)
    );
}
