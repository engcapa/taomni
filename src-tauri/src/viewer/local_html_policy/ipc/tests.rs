use super::*;
use crate::viewer::local_html_policy::{init_schema, read};
use serde_json::json;

fn op(input: Value) -> Request {
    serde_json::from_value(input).unwrap()
}

fn execute(
    db: &mut Connection,
    operation: Request,
    generation: &str,
    owner: &str,
) -> Result<(Response, Option<u64>), &'static str> {
    execute_current(
        db,
        operation,
        generation,
        owner,
        transition::Writers::Legacy,
        || true,
    )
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
fn sqlite_write_reservation_precedes_the_final_owner_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test-policy.sqlite");
    let mut db = Connection::open(&path).unwrap();
    init_schema(&db).unwrap();
    db.busy_timeout(std::time::Duration::ZERO).unwrap();
    let mut other = Connection::open(&path).unwrap();
    let held = other
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let operation = || Request::Save {
        expected: "owner:pending:0".into(),
        scripts: true,
        confirmed: true,
    };
    let gate = transition::Writers::Legacy;
    let mut calls = 0;
    let mut lost = || {
        calls += 1;
        false
    };
    let blocked = execute_current(&mut db, operation(), "profile", "owner:", gate, &mut lost);
    assert_eq!(blocked.unwrap_err(), STORAGE);
    held.rollback().unwrap();
    let stale = execute_current(&mut db, operation(), "profile", "owner:", gate, lost);
    assert_eq!(stale.unwrap_err(), DENIED);
    assert_eq!(calls, 1);
    assert_eq!(db.total_changes(), 0);
    assert_eq!(script_choice::read(&db).unwrap().version(), "pending:0");
}

#[test]
fn a_replaced_window_or_vault_epoch_denies_pending_and_committed_edits_before_mutation() {
    for committed in [false, true] {
        let mut db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        if committed {
            db.execute_batch(
                "INSERT INTO core_document_preferences VALUES(1,1,7,0,'system','conflict',0)",
            )
            .unwrap();
        }
        let before = script_choice::read(&db).unwrap();
        let changes = db.total_changes();
        let expected = format!("owner:{}", before.version());
        let operation = Request::Save {
            expected,
            scripts: true,
            confirmed: true,
        };
        let mut checked = false;
        let denied = execute_current(
            &mut db,
            operation,
            "profile",
            "owner:",
            transition::Writers::Retired,
            || {
                checked = true;
                false
            },
        );
        assert!(checked && db.is_autocommit());
        assert_eq!(denied.unwrap_err(), DENIED);
        assert_eq!(db.total_changes(), changes);
        assert_eq!(script_choice::read(&db).unwrap(), before);
    }
}

fn staged(expected: &str) -> Request {
    op(json!({
        "op":"stage","expected":expected,
        "evidence":{"marker":{"kind":"missing"},"fileOpenScripts":{"kind":"value","value":true}}
    }))
}

#[test]
fn staging_rechecks_authority_and_the_script_revision_inside_one_write_transaction() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    let retired = transition::Writers::Retired;
    let initial = "owner:pending:0";
    assert_eq!(
        execute_current(
            &mut db,
            staged(initial),
            "profile",
            "owner:",
            retired,
            || false,
        )
        .unwrap_err(),
        DENIED
    );
    assert_eq!(db.total_changes(), 0);
    script_choice::save(&mut db, "pending:0", false).unwrap();
    let after_choice = db.total_changes();
    let (stale, _) = execute_current(
        &mut db,
        staged(initial),
        "profile",
        "owner:",
        retired,
        || true,
    )
    .unwrap();
    assert!(!stale.accepted);
    assert_eq!(stale.preference.revision, "owner:pending:1");
    assert_eq!(stale.preference.migration, "needs-evidence");
    assert_eq!(db.total_changes(), after_choice);
    let (fresh, _) = execute_current(
        &mut db,
        staged(&stale.preference.revision),
        "profile",
        "owner:",
        retired,
        || true,
    )
    .unwrap();
    assert!(fresh.accepted && fresh.preference.stored);
    assert!(!fresh.preference.scripts && !fresh.preference.author_scripts_allowed);
    assert_eq!(fresh.preference.migration, "staged");
    assert_eq!(fresh.preference.revision, stale.preference.revision);
    assert_eq!(db.total_changes(), after_choice + 1);
}

#[test]
fn committed_settings_do_not_accept_legacy_staging_even_on_a_matching_revision() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    db.execute_batch("INSERT INTO core_document_preferences VALUES(1,1,7,0,'system','conflict',0)")
        .unwrap();
    let changes = db.total_changes();
    let (result, revision) = execute_current(
        &mut db,
        staged("owner:document:7"),
        "profile",
        "owner:",
        transition::Writers::Retired,
        || true,
    )
    .unwrap();
    assert!(!result.accepted);
    assert_eq!(revision, Some(7));
    assert_eq!(result.preference.migration, "conflict");
    assert_eq!(db.total_changes(), changes);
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
