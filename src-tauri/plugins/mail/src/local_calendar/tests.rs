use super::*;
use std::cell::Cell;
use taomni_mail_api::local_calendar::{DATABASE, DIRECTORY, MAX_ENTRIES, MINUTE};

const NOW: i64 = 1_800_000_000_000;
fn event_at(n: usize, now: i64) -> Event {
    let start = now / MINUTE * MINUTE + 60 * MINUTE;
    Event {
        id: format!("ae150111-aa12-4a41-967e-{n:012}"),
        title: format!("Meeting {n}"),
        start_ms: start,
        end_ms: start + 45 * MINUTE,
        offset_minutes: -210,
    }
}

fn memory() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    let tx = db.transaction().unwrap();
    database::schema(&tx, true).unwrap();
    tx.commit().unwrap();
    db
}

fn change(db: &mut Connection, account: &str, action: Action) -> Result<Outcome, RpcError> {
    store::apply_change(db, &|| Ok(()), |tx| {
        database::schema(tx, false)?;
        database::execute(tx, account, &action, NOW)
    })
}

fn list(db: &Connection, account: &str) -> Vec<Event> {
    let Outcome::Entries { events } =
        database::execute(db, account, &Action::List {}, NOW).unwrap()
    else {
        panic!("not a list")
    };
    events
}

#[test]
fn r576_isolated_calendar_never_upserts_or_deletes_another_accounts_record() {
    let mut db = memory();
    let original = event_at(1, NOW);
    let create = || Action::Create {
        event: original.clone(),
    };
    assert!(database::execute(&db, "alice", &create(), NOW).is_err());
    assert!(
        matches!(change(&mut db,"alice",create()).unwrap(),Outcome::Created{event} if event==original)
    );
    assert!(change(&mut db, "alice", create()).is_err());
    let mut conflict = original.clone();
    conflict.title = "Another title".into();
    assert!(
        change(
            &mut db,
            "alice",
            Action::Create {
                event: conflict.clone()
            }
        )
        .is_err()
    );
    assert!(change(&mut db, "alice", Action::Remove { event: conflict }).is_err());
    let mut duplicate = original.clone();
    duplicate.id = event_at(2, NOW).id.clone();
    assert!(change(&mut db, "alice", Action::Create { event: duplicate }).is_err());
    assert!(list(&db, "alice") == [original.clone()]);
    assert!(list(&db, "bob").is_empty());
    let remove = || Action::Remove {
        event: original.clone(),
    };
    assert!(change(&mut db, "bob", remove()).is_err());
    change(&mut db, "bob", create()).unwrap();
    assert!(
        matches!(change(&mut db,"alice",remove()).unwrap(),Outcome::Removed{id} if id==original.id)
    );
    assert!(list(&db, "alice").is_empty());
    assert!(change(&mut db, "alice", remove()).is_err());
    assert!(list(&db, "bob") == [original]);
}

#[test]
fn r576_full_calendar_is_fully_visible_until_the_person_removes_a_selected_event() {
    let mut db = memory();
    let new = |n| Action::Create {
        event: event_at(n, NOW),
    };
    for n in (0..MAX_ENTRIES).rev() {
        change(&mut db, "primary", new(n)).unwrap();
    }
    assert!(change(&mut db, "primary", new(MAX_ENTRIES)).is_err());
    let rows = list(&db, "primary");
    assert_eq!(rows.len(), MAX_ENTRIES);
    assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id));
    let selected = rows[MAX_ENTRIES - 1].clone();
    let remove = Action::Remove {
        event: selected.clone(),
    };
    let tx = db.transaction().unwrap();
    database::execute(&tx, "primary", &remove, selected.end_ms + MINUTE).unwrap();
    tx.commit().unwrap();
    change(&mut db, "primary", new(MAX_ENTRIES)).unwrap();
    assert_eq!(list(&db, "primary").len(), MAX_ENTRIES);
    assert!(list(&db, "other").is_empty());
}

#[test]
fn r576_revocation_at_transaction_commit_rolls_back_and_unknown_schema_never_receives_an_entry() {
    let mut db = memory();
    let cancelled = Cell::new(false);
    let input = Action::Create {
        event: event_at(1, NOW),
    };
    assert!(
        store::apply_change(
            &mut db,
            &|| if cancelled.get() {
                Err(unavailable())
            } else {
                Ok(())
            },
            |tx| {
                let effect = database::execute(tx, "primary", &input, NOW)?;
                cancelled.set(true);
                Ok(effect)
            }
        )
        .is_err()
    );
    assert!(list(&db, "primary").is_empty());
    db.execute_batch("CREATE TABLE unrelated(x TEXT)").unwrap();
    assert!(change(&mut db, "primary", input).is_err());
    assert!(list(&db, "primary").is_empty());
    let legacy = Connection::open_in_memory().unwrap();
    taomni_mail_engine::cache::init_mail_tables(&legacy).unwrap();
    assert!(database::schema(&legacy, true).is_err());
}

#[test]
#[ignore = "Hosted Mail with a disposable owned account and real private local storage"]
fn native_local_calendar_reopens_without_touching_the_mailbox_or_offering_a_snapshot() {
    use std::fs;
    use taomni_mail_engine::{cache::init_mail_tables, imap_ownership};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap().join("private");
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::create_sqlite_directory(&profile).unwrap();
    #[cfg(unix)]
    std::fs::create_dir(&profile).unwrap();
    let first = Store::new(&profile);
    let data = first.data_root(true).unwrap().unwrap();
    let folder = data.join(DIRECTORY);
    let file = folder.join(DATABASE);
    let mailbox = store::database_for(&data, "primary");
    init_mail_tables(&Connection::open(&mailbox).unwrap()).unwrap();
    let raw = fs::read(&mailbox).unwrap();
    let request = |action| Request {
        account_id: "primary".into(),
        action,
        expires_at_ms: now().unwrap() + 55_000,
    };
    let query = || request(Action::List {});
    assert!(apply(&first, &query(), &|| Ok(())).is_err());
    imap_ownership::mark_owned(&data, "primary").unwrap();
    assert!(
        matches!(apply(&first,&query(),&||Ok(())).unwrap(),Outcome::Entries{events} if events.is_empty())
    );
    assert!(!folder.exists());
    let sample = event_at(7, now().unwrap());
    use taomni_mail_api::local_calendar::availability::{DAY, Window};
    let window = Window {
        first_day_ms: sample.start_ms.div_euclid(DAY) * DAY,
        days: 2,
        offset_minutes: 0,
        from_minute: 0,
        until_minute: 1440,
    };
    let totals = || request(Action::Availability { window });
    assert!(apply(&first, &totals(), &|| Ok(())).is_err());
    assert!(!folder.exists());
    let creation = request(Action::Create {
        event: sample.clone(),
    });
    assert!(apply(&first, &creation, &|| Err(unavailable())).is_err());
    assert!(!folder.exists());
    assert!(
        matches!(apply(&first,&creation,&||Ok(())).unwrap(),Outcome::Created{event} if event==sample)
    );
    drop(first);
    let next = Store::new(&profile);
    assert!(file.is_file());
    assert!(next.snapshot_source("tmcalv01/calendar.db").is_err());
    assert!(next.open_owned_file(&file).is_err());
    assert!(
        matches!(apply(&next,&query(),&||Ok(())).unwrap(),Outcome::Entries{events} if events==[sample.clone()])
    );
    assert_eq!(fs::read(&mailbox).unwrap(), raw);
    let before = fs::read(&file).unwrap();
    assert!(apply(&next, &totals(), &|| Err(unavailable())).is_err());
    let Outcome::Availability { summary } = apply(&next, &totals(), &|| Ok(())).unwrap() else {
        panic!("missing device summary");
    };
    assert!(summary.matches(window, now().unwrap()));
    assert_eq!(summary.rows.iter().map(|r| r.busy_minutes).sum::<u16>(), 45);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read(&mailbox).unwrap(), raw);
    let status = request(Action::Get {
        id: sample.id.clone(),
    });
    assert!(
        matches!(apply(&next,&status,&||Ok(())).unwrap(),Outcome::Found{event} if event==sample)
    );
    let extra = folder.join("sync");
    fs::write(&extra, b"unknown").unwrap();
    assert!(apply(&next, &query(), &|| Ok(())).is_err());
    assert!(apply(&next, &totals(), &|| Ok(())).is_err());
    fs::remove_file(extra).unwrap();
    let remove = request(Action::Remove {
        event: sample.clone(),
    });
    assert!(
        matches!(apply(&next,&remove,&||Ok(())).unwrap(),Outcome::Removed{id} if id==sample.id)
    );
    assert!(matches!(
        apply(&next, &status, &|| Ok(())).unwrap(),
        Outcome::Missing {}
    ));
    assert_eq!(fs::read(&mailbox).unwrap(), raw);
}
