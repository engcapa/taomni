use super::fixtures::{RFC4226_BASE32, connection, hotp_input, key, totp_input};
use crate::models::{MfaAccountPatch, MfaPrefs};
use crate::{ERR_INVALID_INPUT, ERR_KEY_MISMATCH, ERR_NOT_FOUND, operations, store};

#[test]
fn invalid_input_and_duplicate_rejection_leave_no_partial_import() {
    let mut conn = connection();
    let key = key();
    let hotp = hotp_input("Bank");
    let mut invalid = hotp.clone();
    invalid.secret = "not a secret!".into();
    assert!(
        operations::add(&mut conn, &key, &[hotp.clone(), invalid], false)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: secret")
    );
    assert_eq!(store::count_accounts(&conn).unwrap(), 0);

    let original = operations::add(&mut conn, &key, &[hotp.clone()], false)
        .unwrap()
        .added
        .remove(0);
    let totp = totp_input("Mail", "JBSWY3DPEHPK3PXP");
    assert_eq!(
        operations::add(&mut conn, &key, &[totp.clone(), hotp.clone()], false).unwrap_err(),
        format!("{ERR_INVALID_INPUT}: secret: account already exists")
    );
    assert_eq!(store::list_accounts(&conn).unwrap(), vec![original.clone()]);

    let imported = operations::add(&mut conn, &key, &[hotp, totp.clone(), totp], true).unwrap();
    assert_eq!(imported.duplicates, [0, 2]);
    assert_eq!(imported.added.len(), 1);
    assert_eq!(imported.added[0].issuer, "Mail");
    assert_eq!(store::count_accounts(&conn).unwrap(), 2);
    assert_eq!(
        store::get_account(&conn, &original.id).unwrap(),
        Some(original)
    );
}

#[test]
fn inspection_reports_fields_and_duplicates_without_mutating_accounts() {
    let mut conn = connection();
    let key = key();
    let input = hotp_input("Bank");
    let original = operations::add(&mut conn, &key, &[input.clone()], false)
        .unwrap()
        .added
        .remove(0);
    let mut invalid = input.clone();
    invalid.algorithm = "MD5".into();
    let result = operations::inspect(&conn, &key, &[input, invalid]).unwrap();
    assert!(result[0].ok);
    assert_eq!(
        result[0].duplicate_of.as_deref(),
        Some(original.id.as_str())
    );
    assert_eq!(result[0].error, None);
    assert!(!result[1].ok);
    assert!(
        result[1]
            .error
            .as_ref()
            .unwrap()
            .starts_with("MFA_INVALID_INPUT: algorithm")
    );
    assert_eq!(result[1].duplicate_of, None);
    assert_eq!(store::list_accounts(&conn).unwrap(), vec![original]);
}

#[test]
fn code_selection_hotp_next_and_export_preserve_existing_wire_contracts() {
    let mut conn = connection();
    let key = key();
    let added = operations::add(
        &mut conn,
        &key,
        &[hotp_input("Bank"), totp_input("Mail", "JBSWY3DPEHPK3PXP")],
        false,
    )
    .unwrap()
    .added;
    let ids = vec![added[0].id.clone()];
    let current = operations::codes(&conn, &key, Some(&ids), 59_000).unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].id, added[0].id);
    assert_eq!(current[0].code, "755224");
    assert_eq!(current[0].counter, 0);
    assert_eq!(current[0].valid_until_ms, None);
    let next = operations::hotp_next(&mut conn, &key, &ids[0]).unwrap();
    assert_eq!((next.code.as_str(), next.counter), ("287082", 1));
    assert_eq!(
        operations::hotp_next(&mut conn, &key, &added[1].id).unwrap_err(),
        ERR_NOT_FOUND
    );
    assert_eq!(
        store::get_account(&conn, &added[1].id)
            .unwrap()
            .unwrap()
            .counter,
        0
    );
    assert!(
        operations::codes(&conn, &key, Some(&[]), 59_000)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        operations::codes(&conn, &key, None, 59_000).unwrap().len(),
        2
    );
    assert_eq!(
        operations::export_uri(&conn, &key, &ids[0]).unwrap(),
        format!(
            "otpauth://hotp/Bank:qa.hotp%40example.com?secret={RFC4226_BASE32}&issuer=Bank&algorithm=SHA1&digits=6&counter=1"
        )
    );
    assert_eq!(
        operations::export_uri(&conn, &key, "missing").unwrap_err(),
        ERR_NOT_FOUND
    );

    let snapshot = serde_json::to_value(operations::list(&conn).unwrap()).unwrap();
    assert_eq!(
        snapshot["accounts"][0]["accountName"],
        "qa.hotp@example.com"
    );
    assert_eq!(snapshot["accounts"][0]["counter"], 1);
    assert_eq!(snapshot["prefs"]["sortMode"], "custom");
    for account in snapshot["accounts"].as_array().unwrap() {
        for field in ["secret", "secretCt", "secretNonce", "fingerprint"] {
            assert!(account.get(field).is_none(), "response leaked {field}");
        }
    }
    let sealed = store::get_sealed(&conn, &ids[0]).unwrap().unwrap();
    assert!(
        !sealed
            .ciphertext
            .windows(20)
            .any(|part| part == b"12345678901234567890")
    );
    conn.execute(
        "UPDATE mfa_accounts SET secret_nonce = zeroblob(12) WHERE id = ?1",
        [&ids[0]],
    )
    .unwrap();
    assert_eq!(
        operations::codes(&conn, &key, Some(&ids), 59_000).unwrap_err(),
        ERR_KEY_MISMATCH
    );
}

#[test]
fn metadata_preferences_usage_order_and_deletion_keep_account_secrets_bound() {
    let mut conn = connection();
    let key = key();
    let added = operations::add(
        &mut conn,
        &key,
        &[hotp_input("Bank"), totp_input("Mail", "JBSWY3DPEHPK3PXP")],
        false,
    )
    .unwrap()
    .added;
    let id = &added[0].id;
    let sealed_before = store::get_sealed(&conn, id).unwrap().unwrap();
    let patch = MfaAccountPatch {
        issuer: " Renamed ".into(),
        account_name: "new@example.com".into(),
        group: " Ops ".into(),
        note: " rotate yearly ".into(),
        pinned: true,
    };
    let account = operations::update(&conn, id, &patch).unwrap();
    assert_eq!(
        (
            account.issuer.as_str(),
            account.group.as_str(),
            account.note.as_str()
        ),
        ("Renamed", "Ops", "rotate yearly")
    );
    assert!(account.pinned);
    assert_eq!(
        (account.id.as_str(), account.created_at),
        (id.as_str(), added[0].created_at)
    );
    assert!(account.updated_at >= added[0].updated_at);
    let sealed_after = store::get_sealed(&conn, id).unwrap().unwrap();
    assert_eq!(sealed_after.ciphertext, sealed_before.ciphertext);
    assert_eq!(sealed_after.nonce, sealed_before.nonce);
    let used = operations::mark_used(&conn, id).unwrap();
    assert_eq!(used.use_count, 1);
    assert!(used.last_used_at.is_some());
    operations::reorder(
        &mut conn,
        &[added[1].id.clone(), "missing".into(), added[1].id.clone()],
    )
    .unwrap();
    let prefs = MfaPrefs {
        sort_mode: "issuer".into(),
        group_filter: "Ops".into(),
    };
    operations::set_prefs(&mut conn, &prefs).unwrap();
    let snapshot = operations::list(&conn).unwrap();
    assert_eq!(snapshot.prefs, prefs);
    assert_eq!(
        snapshot
            .accounts
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        [added[1].id.as_str(), id.as_str()]
    );
    assert_eq!(
        operations::delete(&conn, "missing").unwrap_err(),
        ERR_NOT_FOUND
    );
    operations::delete(&conn, id).unwrap();
    assert_eq!(operations::mark_used(&conn, id).unwrap_err(), ERR_NOT_FOUND);
    assert_eq!(
        operations::update(&conn, id, &patch).unwrap_err(),
        ERR_NOT_FOUND
    );
    assert_eq!(
        operations::list(&conn).unwrap().accounts,
        vec![store::get_account(&conn, &added[1].id).unwrap().unwrap()]
    );
}

#[test]
fn hotp_advance_decrypt_failure_and_invalid_metadata_never_commit() {
    let mut conn = connection();
    let key = key();
    let id = operations::add(&mut conn, &key, &[hotp_input("Fixture")], false)
        .unwrap()
        .added
        .remove(0)
        .id;
    let before = store::get_account(&conn, &id).unwrap().unwrap();
    let wrong_key = zeroize::Zeroizing::new([0x22; 32]);
    assert_eq!(
        operations::hotp_next(&mut conn, &wrong_key, &id).unwrap_err(),
        ERR_KEY_MISMATCH
    );
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap(), before);
    assert!(conn.is_autocommit());
    let original = store::get_sealed(&conn, &id).unwrap().unwrap();
    conn.execute(
        "UPDATE mfa_accounts SET secret_nonce = zeroblob(12) WHERE id = ?1",
        [&id],
    )
    .unwrap();
    assert_eq!(
        operations::hotp_next(&mut conn, &key, &id).unwrap_err(),
        ERR_KEY_MISMATCH
    );
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap(), before);
    conn.execute(
        "UPDATE mfa_accounts SET secret_nonce = ?2, digits = 100 WHERE id = ?1",
        rusqlite::params![id, original.nonce],
    )
    .unwrap();
    assert!(
        operations::hotp_next(&mut conn, &key, &id)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: digits")
    );
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap().counter, 0);
    conn.execute("UPDATE mfa_accounts SET digits = 6 WHERE id = ?1", [&id])
        .unwrap();
    let next = operations::hotp_next(&mut conn, &key, &id).unwrap();
    assert_eq!((next.code.as_str(), next.counter), ("287082", 1));
}

#[test]
fn hotp_counter_signed_sqlite_bounds_and_corrupt_rows_fail_closed() {
    let mut conn = connection();
    let key = key();
    let mut invalid = hotp_input("Fixture");
    invalid.counter = i64::MAX as u64 + 1;
    assert!(
        operations::add(&mut conn, &key, &[invalid], false)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: counter")
    );
    assert_eq!(store::count_accounts(&conn).unwrap(), 0);
    let mut invalid_direct = store::validate_input(&hotp_input("Fixture")).unwrap();
    invalid_direct.counter = u64::MAX;
    assert!(
        store::insert_account(&conn, &key, &invalid_direct)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: counter")
    );
    let mut limit = hotp_input("Fixture");
    limit.counter = i64::MAX as u64 - 1;
    let id = operations::add(&mut conn, &key, &[limit], false)
        .unwrap()
        .added
        .remove(0)
        .id;
    let terminal = operations::hotp_next(&mut conn, &key, &id).unwrap();
    assert_eq!(terminal.counter, i64::MAX as u64);
    assert_eq!(
        terminal.code,
        crate::otp::hotp(
            b"12345678901234567890",
            i64::MAX as u64,
            6,
            crate::otp::OtpAlgorithm::Sha1
        )
    );
    let before = store::get_account(&conn, &id).unwrap().unwrap();
    assert!(
        operations::hotp_next(&mut conn, &key, &id)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: counter")
    );
    assert!(
        store::increment_counter(&conn, &id)
            .unwrap_err()
            .starts_with("MFA_INVALID_INPUT: counter")
    );
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap(), before);
    let raw: (String, i64) = conn
        .query_row(
            "SELECT typeof(counter), counter FROM mfa_accounts WHERE id=?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(raw, ("integer".into(), i64::MAX));
    // Previous overflowing/wrapped legacy data is not silently clamped to
    // counter zero, and neither advance entrance mutates it.
    for value in [
        rusqlite::types::Value::Integer(-1),
        rusqlite::types::Value::Real(9_223_372_036_854_775_808.0),
    ] {
        conn.execute(
            "UPDATE mfa_accounts SET counter=?2 WHERE id=?1",
            rusqlite::params![id, value],
        )
        .unwrap();
        assert!(operations::codes(&conn, &key, None, 0).is_err());
        assert!(
            operations::hotp_next(&mut conn, &key, &id)
                .unwrap_err()
                .starts_with("MFA_INVALID_INPUT: counter")
        );
        assert!(store::increment_counter(&conn, &id).is_err());
        let actual: rusqlite::types::Value = conn
            .query_row("SELECT counter FROM mfa_accounts WHERE id=?1", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(actual, value);
    }
}

#[test]
fn hotp_failed_commit_and_outer_rollback_leave_no_counter_advance() {
    let mut conn = connection();
    let key = key();
    let id = operations::add(&mut conn, &key, &[hotp_input("Fixture")], false)
        .unwrap()
        .added
        .remove(0)
        .id;
    // Fail the outermost savepoint's RELEASE/commit, not the UPDATE itself.
    conn.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE fixture_parents(id INTEGER PRIMARY KEY);
        CREATE TABLE fixture_children(parent INTEGER REFERENCES fixture_parents(id) DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER fixture_fail_commit AFTER UPDATE OF counter ON mfa_accounts BEGIN
            INSERT INTO fixture_children VALUES(99);
        END;").unwrap();
    let before = store::get_account(&conn, &id).unwrap().unwrap();
    assert!(operations::hotp_next(&mut conn, &key, &id).is_err());
    assert!(conn.is_autocommit());
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap(), before);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM fixture_children", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    conn.execute_batch("DROP TRIGGER fixture_fail_commit; BEGIN IMMEDIATE;")
        .unwrap();
    // The signed host's outer admission transaction remains in control:
    // intermediate engine results are not exterior IPC receipts.
    assert!(operations::hotp_next(&mut conn, &key, &id).is_err());
    let staged = operations::hotp_next_in_transaction(&mut conn, &key, &id).unwrap();
    assert_eq!(staged.counter, 1);
    conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(store::get_account(&conn, &id).unwrap().unwrap(), before);
    assert!(operations::hotp_next_in_transaction(&mut conn, &key, &id).is_err());
    let committed = operations::hotp_next(&mut conn, &key, &id).unwrap();
    assert_eq!((committed.code.as_str(), committed.counter), ("287082", 1));
}

#[test]
fn concurrent_hotp_advances_return_distinct_committed_counters_after_reopen() {
    use std::{
        fs,
        path::PathBuf,
        sync::{Arc, Barrier},
        thread,
        time::Duration,
    };
    struct Disposable(PathBuf);
    impl Drop for Disposable {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir =
        Disposable(std::env::temp_dir().join(format!("taomni-hotp-unit-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&dir.0).unwrap();
    let db = dir.0.join("mfa.db");
    let mut setup = store::open_db(&db).unwrap();
    let key = key();
    let id = operations::add(&mut setup, &key, &[hotp_input("Fixture")], false)
        .unwrap()
        .added
        .remove(0)
        .id;
    drop(setup);
    const THREADS: usize = 6;
    const ADVANCES: usize = 12;
    let connections: Vec<_> = (0..THREADS)
        .map(|_| {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.busy_timeout(Duration::from_secs(15)).unwrap();
            conn
        })
        .collect();
    let barrier = Arc::new(Barrier::new(THREADS));
    let workers: Vec<_> = connections
        .into_iter()
        .map(|mut conn| {
            let barrier = barrier.clone();
            let id = id.clone();
            thread::spawn(move || {
                let key = super::fixtures::key();
                barrier.wait();
                (0..ADVANCES)
                    .map(|_| operations::hotp_next(&mut conn, &key, &id).unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut advances: Vec<_> = workers
        .into_iter()
        .flat_map(|w| w.join().unwrap())
        .collect();
    advances.sort_by_key(|result| result.counter);
    // Uniqueness is on moving factors, not six-digit strings (RFC collisions
    // are possible for different factors). Every response corresponds to its
    // own exact committed increment, never a later connection's snapshot.
    for (index, result) in advances.iter().enumerate() {
        let expected = index as u64 + 1;
        assert_eq!(result.counter, expected);
        assert_eq!(
            result.code,
            crate::otp::hotp(
                b"12345678901234567890",
                expected,
                6,
                crate::otp::OtpAlgorithm::Sha1
            )
        );
    }
    assert_eq!(advances.len(), THREADS * ADVANCES);
    let mut reopened = rusqlite::Connection::open(&db).unwrap();
    let final_counter = (THREADS * ADVANCES) as u64;
    assert_eq!(
        store::get_account(&reopened, &id).unwrap().unwrap().counter,
        final_counter
    );
    assert_eq!(
        operations::hotp_next(&mut reopened, &key, &id)
            .unwrap()
            .counter,
        final_counter + 1
    );
}
