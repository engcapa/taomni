use super::*;

fn fixture() -> (Connection, BookmarkTarget) {
    let conn = Connection::open_in_memory().unwrap();
    init_db(&conn).unwrap();
    conn.execute_batch(
        "INSERT INTO sessions (id, name, session_type, host, port, created_at, updated_at)
         VALUES ('docs', 'Original', 'Browser', 'docs.test', 8443, 1, 1),
                ('other', 'Unrelated', 'Browser', 'docs.test', 8443, 1, 1),
                ('shell', 'Shell', 'SSH', 'docs.test', 8443, 1, 1)",
    )
    .unwrap();
    let target = BookmarkTarget {
        created_at: 1,
        host: "docs.test".to_string(),
        port: 8443,
    };
    (conn, target)
}

#[test]
fn credit_only_the_dispatched_bookmark_even_with_an_equal_url() {
    let (conn, target) = fixture();
    update_last_connected(&conn, "docs", 10).unwrap();
    assert_eq!(get_session(&conn, "docs").unwrap().last_connected_at, None);
    assert!(!record_connection(&conn, "shell", 20, Some(&target)).unwrap());
    update_last_connected(&conn, "shell", 30).unwrap();
    assert_eq!(
        get_session(&conn, "shell").unwrap().last_connected_at,
        Some(30)
    );
    conn.execute("UPDATE sessions SET name = 'Renamed' WHERE id = 'docs'", [])
        .unwrap();
    assert!(record_connection(&conn, "docs", 40, Some(&target)).unwrap());
    assert_eq!(
        get_session(&conn, "docs").unwrap().last_connected_at,
        Some(40)
    );
    assert_eq!(get_session(&conn, "other").unwrap().last_connected_at, None);
}

#[test]
fn refuse_changed_replaced_or_deleted_targets_after_dispatch() {
    for update in [
        "UPDATE sessions SET host = 'replacement.test'",
        "UPDATE sessions SET port = 443",
        "UPDATE sessions SET session_type = 'SSH'",
        "UPDATE sessions SET created_at = 2",
        "DELETE FROM sessions",
    ] {
        let (conn, target) = fixture();
        conn.execute(update, []).unwrap();
        assert!(!record_connection(&conn, "docs", 30, Some(&target)).unwrap());
        let writes: i64 = conn
            .query_row("SELECT count(last_connected_at) FROM sessions", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(writes, 0);
    }
}

#[test]
fn reject_session_payloads_that_include_unrelated_fields() {
    let input = serde_json::json!({
        "created_at": 1, "host": "docs.test", "port": 8443, "options_json": "{}"
    });
    assert!(serde_json::from_value::<BookmarkTarget>(input).is_err());
}
