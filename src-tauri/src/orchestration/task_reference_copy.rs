//! Additional checks for the desktop owner's fixed task-ID copy. The existing
//! clipboard action still checks the grant, Vault, confirmation and replay key.
//! No text is obtained from a title, an event or the system clipboard here.
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Copy {
    action: String,
    human_confirmed: bool,
    text: String,
    task_reference: Reference,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reference {
    generation: String,
    subscription_id: String,
    run_id: String,
    revision: String,
    created_at_ms: i64,
    updated_at_ms: i64,
    reviewed_at_ms: i64,
}

fn generated(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|suffix| {
        uuid::Uuid::parse_str(suffix).is_ok_and(|v| {
            v.get_version_num() == 4
                && v.get_variant() == uuid::Variant::RFC4122
                && v.simple().to_string() == suffix
        })
    })
}

pub(super) fn subscription(
    conn: &Connection,
    generation: &str,
    body: &Value,
    now: i64,
) -> Option<String> {
    let input: Copy = serde_json::from_value(body.clone()).ok()?;
    let r = input.task_reference;
    let revision: i64 = r.revision.parse().ok()?;
    if input.action != "clipboard.write_text"
        || !input.human_confirmed
        || !generated(&input.text, "task-")
        || !generated(&r.run_id, "run-")
        || generation.is_empty()
        || r.generation != generation
        || r.subscription_id.is_empty()
        || revision <= 0
        || revision.to_string() != r.revision
        || r.created_at_ms <= 0
        || r.updated_at_ms < r.created_at_ms
        || r.reviewed_at_ms < r.updated_at_ms
        || now < r.reviewed_at_ms
        || now - r.reviewed_at_ms >= 60_000
    {
        return None;
    }
    let found = conn
        .query_row(
            "SELECT COUNT(*) FROM tasks t JOIN runs r ON r.id=t.run_id
          WHERE t.id=?1 AND r.id=?2 AND t.revision=?3
            AND t.created_at=?4 AND t.updated_at=?5
            AND r.coordinator_principal='desktop-human' AND r.state IN ('active','settled')",
            params![
                input.text,
                r.run_id,
                revision,
                r.created_at_ms,
                r.updated_at_ms
            ],
            |row| row.get::<_, i64>(0),
        )
        .ok()?;
    (found == 1).then_some(r.subscription_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (Connection, Value) {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE runs(id TEXT, coordinator_principal TEXT, state TEXT);
             CREATE TABLE tasks(id TEXT, run_id TEXT, revision INTEGER, created_at INTEGER, updated_at INTEGER);
             INSERT INTO runs VALUES('run-11111111111141118111111111111111','desktop-human','active');
             INSERT INTO tasks SELECT 'task-22222222222242229222222222222222',id,7,100,120 FROM runs;"
        ).unwrap();
        (
            db,
            json!({
                "action":"clipboard.write_text","text":"task-22222222222242229222222222222222","humanConfirmed":true,
                "taskReference":{"generation":"g","subscriptionId":"sub","runId":"run-11111111111141118111111111111111",
                   "revision":"7","createdAtMs":100,"updatedAtMs":120,"reviewedAtMs":200}
            }),
        )
    }

    #[test]
    fn r2376_exact_task_copy_rejects_expiry_or_a_different_reference() {
        let (db, body) = fixture();
        assert_eq!(
            subscription(&db, "g", &body, 60_199).as_deref(),
            Some("sub")
        );
        for now in [199, 60_200] {
            assert!(subscription(&db, "g", &body, now).is_none());
        }
        assert!(subscription(&db, "other", &body, 200).is_none());
        for (field, value) in [
            ("runId", json!("run-11111111111141118111111111111112")),
            ("subscriptionId", json!("")),
            ("createdAtMs", json!(101)),
            ("updatedAtMs", json!(121)),
            ("revision", json!("07")),
            ("revision", json!("8")),
            ("title", json!("private")),
        ] {
            let mut changed = body.clone();
            changed["taskReference"][field] = value;
            assert!(subscription(&db, "g", &changed, 201).is_none());
        }
    }

    #[test]
    fn r2376_task_copy_never_accepts_a_label_extra_argument_or_unconfirmed_text() {
        let (db, body) = fixture();
        for (field, value) in [
            ("action", json!("different")),
            ("humanConfirmed", json!(false)),
            ("approvalId", json!("other")),
            ("text", json!("private")),
            ("text", json!("task-22222222222242229222222222222223")),
            ("text", json!("task-22222222222242229222222222222222\n")),
        ] {
            let mut changed = body.clone();
            changed[field] = value;
            assert!(subscription(&db, "g", &changed, 201).is_none());
        }
        db.execute("UPDATE tasks SET id='private'", []).unwrap();
        let mut changed = body;
        changed["text"] = json!("private");
        assert!(subscription(&db, "g", &changed, 201).is_none());
    }

    #[test]
    fn r2376_task_copy_requires_one_matching_row_from_an_owner_run() {
        for statement in [
            "UPDATE runs SET coordinator_principal='worker'",
            "UPDATE runs SET state='archived'",
            "DELETE FROM tasks",
            "UPDATE tasks SET revision=8",
            "INSERT INTO tasks SELECT * FROM tasks",
        ] {
            let (db, body) = fixture();
            db.execute(statement, []).unwrap();
            assert!(subscription(&db, "g", &body, 201).is_none());
        }
    }
}
