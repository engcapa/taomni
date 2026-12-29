use super::*;
use crate::viewer::local_html_policy::{init_schema, read};
use serde_json::json;

fn op(input: Value) -> Request {
    serde_json::from_value(input).unwrap()
}

#[test]
fn only_the_original_resources_table_keeps_the_settings_receipt() {
    let mut main = ResourceTable::default();
    let current = session(&mut main);
    assert!(attached(&main, &current));
    assert!(Arc::ptr_eq(&current, &session(&mut main)));
    let mut other = ResourceTable::default();
    assert!(!attached(&other, &current));
    assert_ne!(current.0, session(&mut other).0);
}

#[test]
fn an_old_owner_or_lock_epoch_cannot_apply_script_confirmation() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    let key = "owner:profile:2:";
    let (first, revision) = execute(&mut db, Request::Read {}, "profile", key).unwrap();
    assert!(revision.is_none());
    assert!(!first.preference.scripts);
    assert!(!first.preference.stored);
    assert_eq!(first.preference.migration, "pending");
    let change = |confirmed| {
        op(json!({
            "op":"save","expected":first.preference.revision,"scripts":true,"confirmed":confirmed
        }))
    };
    for other in ["new:profile:2:", "owner:other:2:", "owner:profile:3:"] {
        assert_eq!(
            execute(&mut db, change(true), "profile", other).unwrap_err(),
            DENIED
        );
    }
    assert_eq!(
        execute(&mut db, change(false), "profile", key).unwrap_err(),
        DENIED
    );
    let (saved, revision) = execute(&mut db, change(true), "profile", key).unwrap();
    assert!(saved.accepted && saved.preference.scripts && saved.preference.stored);
    assert!(!saved.preference.author_scripts_allowed);
    assert!(revision.is_none());
    let (conflict, _) = execute(&mut db, change(true), "profile", key).unwrap();
    assert!(!conflict.accepted);
    assert_eq!(conflict.preference.revision, saved.preference.revision);
    assert_eq!(read(&db).unwrap(), None);
}

#[test]
fn ordinary_commands_reject_activation_requests_foreign_data_and_link_changes() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    let input = json!({
        "op":"stage","expected":"owner:pending:0",
        "evidence":{"marker":{"kind":"missing"},"fileOpenScripts":{"kind":"value","value":true}}
    });
    assert_eq!(
        execute(&mut db, op(input), "profile", "owner:").unwrap_err(),
        DENIED
    );
    for key in [
        "origin",
        "network",
        "generation",
        "authorScriptsAllowed",
        "owner",
        "link",
        "proxy",
        "retired",
    ] {
        let mut request =
            json!({"op":"save","expected":"owner:pending:0","scripts":true,"confirmed":true});
        request[key] = json!(true);
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    assert_eq!(read(&db).unwrap(), None);
}

#[test]
fn committed_choice_readback_retains_history_and_cannot_authorize_scripts() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    db.execute_batch("INSERT INTO core_document_preferences VALUES(1,1,8,0,'system','conflict',0)")
        .unwrap();
    let (result, revision) = execute(
        &mut db,
        op(json!({
            "op":"save","expected":"owner:document:8","scripts":true,"confirmed":true
        })),
        "profile",
        "owner:",
    )
    .unwrap();
    assert_eq!(revision, Some(9));
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({
            "accepted":true,
            "preference":{
                "scripts":true,"stored":true,"migration":"conflict",
                "revision":"owner:document:9","authorScriptsAllowed":false
            }
        })
    );
    assert_eq!(
        read(&db).unwrap().unwrap().link,
        crate::viewer::local_html_policy::Link::System
    );
}
