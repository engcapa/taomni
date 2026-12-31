use super::super::super::{COMMAND, OrchestrationService, Permission, authority};
use super::super::{Action, Command, Effect, Input};
use super::*;
use crate::plugin::{LifecycleState, PluginRecord};
use serde_json::{Value, json};
use taomni_mail_api::local_calendar::{
    Event, INITIAL_VERSION, METHOD, MINUTE, VERSION,
    availability::{DAY, Day},
};

fn selected() -> Window {
    Window {
        first_day_ms: now_ms().div_euclid(DAY) * DAY,
        days: 2,
        offset_minutes: 0,
        from_minute: 480,
        until_minute: 1080,
    }
}
fn summary(window: Window) -> Summary {
    Summary {
        window,
        rows: (0..window.days)
            .map(|i| Day {
                day_ms: window.date(i).unwrap(),
                busy_minutes: 30,
                free_minutes: 570,
            })
            .collect(),
    }
}
fn pending() -> Pending {
    let start = selected().first_day_ms + 120 * MINUTE;
    Pending::new(
        "owner",
        &Event {
            id: "efa6f805-b034-491e-8d71-000000000001".into(),
            title: "Not disclosed".into(),
            start_ms: start,
            end_ms: start + 30 * MINUTE,
            offset_minutes: 0,
        },
        Effect::Create,
    )
}

#[test]
fn r1396_availability_is_a_separate_local_read_only_for_the_reviewed_signed_mail_version() {
    let mut record:PluginRecord=serde_json::from_value(json!({
        "manifest":serde_json::from_str::<Value>(include_str!("../../../../plugins/mail/module.json")).unwrap(),
        "state":"enabled","reason":null,"dataRetained":true
    })).unwrap();
    assert_eq!(record.manifest.version, VERSION);
    assert_eq!(VERSION, "0.1.63");
    assert_eq!(INITIAL_VERSION, "0.1.62");
    let action = Action::DeviceAvailability;
    assert!(action.methods() == [METHOD]);
    assert_eq!(action.name(), "calendar.list");
    authority::validate(&record, action).unwrap();
    let mut old = record.clone();
    old.manifest.version = INITIAL_VERSION.into();
    for previous in [
        Action::DeviceCreate,
        Action::DeviceList,
        Action::DeviceRemove,
    ] {
        authority::validate(&old, previous).unwrap();
    }
    assert!(authority::validate(&old, action).is_err());
    for n in 0..8 {
        let mut bad = record.clone();
        match n {
            0 => bad.manifest.version = "0.1.63-rc".into(),
            1 => bad.manifest.version = "0.1.64".into(),
            2 => bad.state = LifecycleState::Disabled,
            3 => {
                bad.manifest.commands.remove(METHOD);
            }
            4 => {
                bad.manifest
                    .commands
                    .remove(taomni_mail_api::IMAP_MAILBOX_OWNER);
            }
            5 => bad.manifest.permissions.clear(),
            6 => bad.manifest.entry.host = None,
            _ => bad.manifest.entry.protocol = 2,
        }
        assert!(authority::validate(&bad, action).is_err());
    }
    record.manifest.version = "0.1.61".into();
    authority::validate(&record, Action::Calendar).unwrap();
    assert!(authority::validate(&record, action).is_err());
}

#[test]
fn r1396_calendar_totals_require_a_new_review_and_exact_frozen_window() {
    let w = selected();
    let approved = Decision::review(Input::Availability { window: w }, None, 1, now_ms()).unwrap();
    assert!(approved.action() == Action::DeviceAvailability && approved.source().is_none());
    assert_eq!(
        approved.preview(),
        json!({"mode":"availability","window":w})
    );
    assert!(matches(&approved, Mode::Availability, Some(w), now_ms()));
    assert!(!matches(&approved, Mode::Availability, None, now_ms()));
    assert!(!matches(
        &approved,
        Mode::Availability,
        Some(w),
        now_ms() + 32 * DAY
    ));
    for mode in [Mode::List, Mode::Create, Mode::Remove, Mode::Recover] {
        assert!(!matches(&approved, mode, Some(w), now_ms()));
    }
    for bad in [
        Window { days: 3, ..w },
        Window {
            first_day_ms: w.first_day_ms + DAY,
            ..w
        },
        Window {
            offset_minutes: 60,
            first_day_ms: w.first_day_ms - 60 * MINUTE,
            ..w
        },
        Window {
            from_minute: 481,
            ..w
        },
        Window {
            until_minute: 1081,
            ..w
        },
    ] {
        assert!(!matches(&approved, Mode::Availability, Some(bad), now_ms()));
    }
    assert!(matches(&Decision::List, Mode::List, None, now_ms()));
    assert!(!matches(
        &Decision::List,
        Mode::Availability,
        Some(w),
        now_ms()
    ));
    assert!(!matches(&Decision::List, Mode::List, Some(w), now_ms()));
}

#[test]
fn r1396_pending_writes_and_stale_windows_cannot_trigger_even_a_single_host_read() {
    let w = selected();
    assert!(
        Decision::review(
            Input::Availability { window: w },
            Some(pending()),
            1,
            now_ms()
        )
        .is_err()
    );
    assert!(read(w, Some(&pending()), |_| panic!("unresolved write")).is_err());
    for invalid in [
        Window { days: 8, ..w },
        Window {
            first_day_ms: w.first_day_ms - 31 * DAY,
            ..w
        },
        Window {
            until_minute: 479,
            ..w
        },
        Window {
            offset_minutes: 60,
            ..w
        },
    ] {
        assert!(
            Decision::review(Input::Availability { window: invalid }, None, 1, now_ms()).is_err()
        );
        assert!(read(invalid, None, |_| panic!("invalid window")).is_err());
    }
}

#[test]
fn r1396_the_only_allowed_reply_is_a_complete_and_balanced_report_for_the_same_window() {
    let w = selected();
    let report = read(w, None, |action| {
        assert!(matches!(action,Rpc::Availability{window} if window==w));
        Ok(Outcome::Availability {
            summary: summary(w),
        })
    })
    .unwrap();
    let wire = json!(report);
    assert_eq!(
        wire,
        json!({"window":w,"rows":[
            {"dayMs":w.first_day_ms,"busyMinutes":30,"freeMinutes":570},
            {"dayMs":w.first_day_ms+DAY,"busyMinutes":30,"freeMinutes":570},
        ]})
    );
    assert!(read(w, None, |_| Ok(Outcome::Entries { events: vec![] })).is_err());
    assert!(read(w, None, |_| Ok(Outcome::Missing {})).is_err());
    assert!(read(w, None, |_| Err(denied())).is_err());
    for i in 0..5 {
        let mut bad = summary(w);
        match i {
            0 => bad.rows.swap(0, 1),
            1 => bad.rows[1].busy_minutes = 60,
            2 => bad.window.from_minute += 1,
            3 => {
                bad.rows.pop();
            }
            _ => bad.rows[1].day_ms += 1,
        }
        assert!(read(w, None, |_| Ok(Outcome::Availability { summary: bad })).is_err());
    }
}

#[test]
fn r1396_personal_ipc_refuses_dispatch_metadata_plaintext_hidden_operations_and_write_modes() {
    let w = selected();
    let review =
        json!({"type":"review","accountRef":"opaque","input":{"mode":"availability","window":w}});
    let confirm =
        json!({"type":"confirmAvailability","review":"opaque","window":w,"confirmed":true});
    let preview = serde_json::from_value::<Command>(review.clone()).unwrap();
    let run = serde_json::from_value::<Command>(confirm.clone()).unwrap();
    assert!(preview.reviewing() && !preview.writes() && !run.reviewing() && !run.writes());
    for field in [
        "dispatchId",
        "worker",
        "calendar",
        "title",
        "offset",
        "mode",
        "send",
        "recipient",
        "accountId",
        "eventRef",
        "force",
    ] {
        let mut bad = review.clone();
        bad["input"]["window"][field] = json!("bad");
        assert!(serde_json::from_value::<Command>(bad).is_err());
        let mut bad = confirm.clone();
        bad[field] = json!("bad");
        assert!(serde_json::from_value::<Command>(bad).is_err());
    }
    for missing in ["review", "window", "confirmed"] {
        let mut bad = confirm.clone();
        bad.as_object_mut().unwrap().remove(missing);
        assert!(serde_json::from_value::<Command>(bad).is_err());
    }
    for name in [
        "availability",
        "deviceAvailability",
        "DeviceAvailability",
        "calendar.list",
    ] {
        assert!(serde_json::from_value::<Action>(json!(name)).is_err());
    }
}

#[test]
fn r1396_only_the_fixed_scope_is_audited_and_the_personal_result_is_revoked_on_lock() {
    let owner = OrchestrationService::open_in_memory("fixture").unwrap();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let stamp = now_ms();
    let grant = Permission::new(Action::DeviceAvailability, epoch, stamp + 60_000);
    grant.audit(&owner, epoch).unwrap();
    {
        let store = owner.store_guard().unwrap();
        let raw:String = store.conn.query_row(
            "SELECT projection_json FROM events WHERE event_type='domain.personal.calendar' ORDER BY seq DESC LIMIT 1",
            [],|r|r.get(0)
        ).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap(),
            json!({
                "action":"calendar.list","status":"authorized","scope":"deviceAvailability","desktopOnly":true
            })
        );
        assert!(grant.authorize(&store, epoch, stamp + 60_000).is_err());
        assert!(grant.authorize(&store, epoch + 1, stamp).is_err());
        let mut widened = Permission::new(Action::DeviceAvailability, epoch, stamp + 60_000);
        widened.grant.actions.insert("calendar.create".into());
        assert!(widened.authorize(&store, epoch, stamp).is_err());
    }
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(grant.audit(&owner, epoch).is_err());
}

#[test]
fn r1396_upgrading_mail_keeps_the_exact_v1_pending_scope_and_digest_before_any_statistics() {
    use super::super::journal::{Status, finish, pending as lookup, prepare};
    use crate::orchestration::store::OrchestrationStore;
    use sha2::{Digest, Sha256};
    let mut store = OrchestrationStore::open_in_memory("generation").unwrap();
    let id = "efa6f805-b034-491e-8d71-000000000001";
    let event = Event {
        id: id.into(),
        title: "Still pending".into(),
        start_ms: 21000 * DAY,
        end_ms: 21000 * DAY + 30 * MINUTE,
        offset_minutes: 345,
    };
    let item = Pending::new("primary", &event, Effect::Create);
    prepare(&mut store, "primary", &item).unwrap();
    let (scope, digest): (String, String) = store
        .conn
        .query_row(
            "SELECT entity_ref,args_hash FROM idempotency_keys WHERE state='in_flight'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let hash = |bytes: Vec<u8>| hex::encode(Sha256::digest(bytes));
    let method = "personal.mail.device-calendar.v1";
    assert_eq!(
        scope,
        hash(serde_json::to_vec(&(method, "0.1.62", store.generation(), "primary")).unwrap())
    );
    assert_eq!(
        digest,
        hash(
            serde_json::to_vec(&(
                method,
                "0.1.62",
                "primary",
                json!({"effect":"create","id":id}),
                &event
            ))
            .unwrap()
        )
    );
    let unresolved = lookup(&store, "primary").unwrap().unwrap();
    assert!(unresolved.matches("primary", &event));
    assert!(!unresolved.matches("other", &event));
    assert!(lookup(&store, "other").unwrap().is_none());
    assert!(
        read(selected(), Some(&unresolved), |_| panic!(
            "bypassed legacy write"
        ))
        .is_err()
    );
    finish(&mut store, "primary", &unresolved, Status::Present).unwrap();
    assert!(lookup(&store, "primary").unwrap().is_none());
}
