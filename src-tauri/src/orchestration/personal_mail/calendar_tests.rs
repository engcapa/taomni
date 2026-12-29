use super::super::{Action, Command, Permission};
use super::*;
use crate::orchestration::store::OrchestrationStore;

const URL: &str = "https://calendar.example.test/user/";
fn state(now: i64) -> Value {
    json!({"baseUrl":URL,"collectionUrl":"https://calendar.example.test/user/calendar/",
        "lastSync":now-10,"lastError":null})
}
fn event(at: i64, id: usize) -> Value {
    json!({"uid":format!("private-{id}"),"summary":"Review","start":at,"end":at+5,
        "tzid":"UTC","startLocal":"private","allDay":false,"alarmMinutes":10,"location":"private office"})
}

#[test]
fn r291_agenda_requires_fixed_days_the_same_cache_and_recent_sync() {
    let now = now_ms() / 1000;
    for days in [0, 2, 4, 8, 255] {
        assert!(Window::new(days, now * 1000).is_err());
    }
    let window = Window::new(1, now * 1000).unwrap();
    let expected = origin(URL).unwrap();
    assert_eq!(verify(URL, &expected, &state(now), now).unwrap(), now - 10);
    for value in [
        "http://example.org/",
        "https://user:pw@example.org/",
        "https://example.org/?secret",
        "https://example.org/#fragment",
        " https://example.org/",
        "file:///private",
    ] {
        assert!(origin(value).is_err());
    }
    for (key, value) in [
        ("baseUrl", json!("https://calendar.example.test/other/")),
        ("collectionUrl", json!("https://other.test/path/")),
        ("lastSync", json!(now + 1)),
        ("lastSync", json!(now - 61 * DAY)),
        ("lastSync", Value::Null),
        ("lastError", json!("sync failed")),
    ] {
        let mut reply = state(now);
        reply[key] = value;
        assert!(verify(URL, &expected, &reply, now).is_err());
    }
    let mut count = 0;
    assert!(
        window
            .execute(URL, 1, |request| {
                count += 1;
                Ok(match request {
                    Agenda::State if count == 1 => state(now),
                    Agenda::State => state(now - 1),
                    Agenda::Upcoming(1) => json!([event(now + 200, 1)]),
                    _ => panic!(),
                })
            })
            .is_err()
    );
    assert_eq!(count, 3);
}

#[test]
fn r291_agenda_filters_to_the_original_interval_and_drops_private_metadata() {
    let now = now_ms() / 1000;
    let range = Window::new(3, now * 1000).unwrap();
    let mut all_day = event(now + 50, 4);
    all_day["allDay"] = json!(true);
    let mut floating = event(now + 80, 5);
    floating["start"] = Value::Null;
    let mut secret = event(now + 120, 6);
    secret["summary"] = json!("token=private");
    let values = json!([
        event(now - 1, 1),
        event(now, 2),
        all_day,
        floating,
        secret,
        event(now + 3 * DAY, 3)
    ]);
    let result = range.project(values, now - 1, 1).unwrap();
    assert_eq!(
        result["items"],
        json!([{"title":"Review","startMs":now*1000}])
    );
    assert_eq!(result["limited"], true);
    assert_eq!(result["lastSyncMs"], (now - 1) * 1000);
    assert!(!result.to_string().contains("private"));
    assert!(!result.to_string().contains("uid"));
}

#[test]
fn r291_agenda_rejects_reordered_duplicate_and_overflowing_responses() {
    let now = now_ms() / 1000;
    let range = Window::new(7, now * 1000).unwrap();
    let many = (0..40)
        .map(|i| event(now + i, i as usize))
        .collect::<Vec<_>>();
    let result = range.project(json!(many), now, 1).unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 32);
    assert_eq!(result["limited"], true);
    for invalid in [
        json!([event(now + 1, 1), event(now, 2)]),
        json!([event(now, 1), event(now, 1)]),
        json!([{"summary":"incomplete"}]),
        Value::Array(vec![Value::Null; 513]),
    ] {
        assert!(range.project(invalid, now, 1).is_err());
    }
}

#[test]
fn r291_calendar_is_read_only_and_not_discoverable_through_the_lookup_command() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let mut perm = Permission::new(Action::Calendar, 1, 200);
    perm.authorize(&store, 1, 100).unwrap();
    assert_eq!(
        perm.grant.actions.into_iter().collect::<Vec<_>>(),
        vec!["calendar.list"]
    );
    perm.grant.actions = ["calendar.create".to_owned()].into_iter().collect();
    assert!(perm.authorize(&store, 1, 100).is_err());
    for command in [
        json!({"type":"review","accountRef":"a","query":"q","action":"calendar.list"}),
        json!({"type":"reviewAgenda","accountRef":"a","days":1,"url":URL}),
        json!({"type":"reviewAgenda","accountRef":"a","days":1,"import":true}),
        json!({"type":"reviewAgenda","accountRef":"a","days":1,"action":"calendar.create"}),
    ] {
        assert!(serde_json::from_value::<Command>(command).is_err());
    }
}

#[test]
fn r291_calendar_projects_a_real_in_memory_mail_cache_without_creating_ownership() {
    use taomni_mail_storage::{
        agenda::{AgendaAction, handoff::is_owned},
        cache::init_mail_tables,
    };
    let db = rusqlite::Connection::open_in_memory().unwrap();
    init_mail_tables(&db).unwrap();
    super::super::hosted::seed_agenda(&db);
    let changes = db.total_changes();
    let range = Window::new(1, now_ms()).unwrap();
    let result = range
        .execute(URL, 1, |query| {
            let action = match query {
                Agenda::State => AgendaAction::ReadState,
                Agenda::Upcoming(days) => AgendaAction::List { days: days.into() },
            };
            Ok(action.execute(&db, "default").unwrap())
        })
        .unwrap();
    assert_eq!(result["items"][0]["title"], "Sample event");
    assert_eq!(result["limited"], false);
    assert!(!result.to_string().contains("private room"));
    assert!(!result.to_string().contains("calendar.example.test"));
    assert_eq!(db.total_changes(), changes);
    assert!(!is_owned(&db, "default").unwrap());
}
