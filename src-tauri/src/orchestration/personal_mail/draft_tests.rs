use super::super::{Command, OrchestrationService, Permission};
use super::*;
use crate::orchestration::store::OrchestrationStore;
use rusqlite::Connection;
use std::cell::Cell;
use taomni_mail_storage::{
    cache::init_mail_tables,
    drafts::{MailDraftSaveRequest, get_mail_draft, list_mail_drafts, save_mail_draft},
};

const ACCOUNT: &str = "sample-mail";
const TO: &str = "receiver@example.test";
const SUBJECT: &str = "Travel plan";
const TEXT: &str = "First line\nSecond line";

fn content() -> Content {
    Content::new(TO.into(), SUBJECT.into(), TEXT.into(), 1).unwrap()
}
fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    init_mail_tables(&db).unwrap();
    db
}
fn host(db: &Connection, op: Draft<'_>) -> Value {
    match op {
        Draft::Get(id) => json!(get_mail_draft(db, ACCOUNT, &id.to_string()).unwrap()),
        Draft::Save {
            id,
            to,
            subject,
            text,
        } => {
            let input: MailDraftSaveRequest = serde_json::from_value(json!({
                "id":id.to_string(),"subject":subject,"to":[to],"textBody":text
            }))
            .unwrap();
            json!(save_mail_draft(db, ACCOUNT, input).unwrap())
        }
    }
}

#[test]
fn r306_local_draft_validates_one_recipient_and_plain_text_and_denies_header_and_effect_fields() {
    for to in [
        "",
        ".x@a.test",
        "z.@a.test",
        "a..b@a.test",
        "a@b",
        "A <a@a.test>",
        "a@b.test,c@b.test",
        "a@b.test\nBcc: x@a.test",
        "a@-bad.example",
        "a@b.test ",
    ] {
        assert!(Content::new(to.into(), SUBJECT.into(), TEXT.into(), 1).is_err());
    }
    for subject in [
        "x\nBcc: abc",
        "<script>",
        "token=abc123xyz",
        &"中".repeat(86),
    ] {
        assert!(Content::new(TO.into(), subject.into(), TEXT.into(), 1).is_err());
    }
    for text in [
        "\n\t",
        "Header\r\nbody",
        "a\u{202e}b",
        "<html>",
        "https://example.test",
        &"x".repeat(8193),
    ] {
        assert!(Content::new(TO.into(), SUBJECT.into(), text.into(), 1).is_err());
    }
    let clean = json!({"mode":"save","to":TO,"subject":SUBJECT,"text":TEXT});
    let wire = |draft: Value| json!({"type":"reviewDraft","accountRef":"opaque","draft":draft});
    assert!(serde_json::from_value::<Command>(wire(clean.clone())).is_ok());
    for field in [
        "id",
        "attachments",
        "htmlBody",
        "replyContext",
        "bcc",
        "remoteDraftUid",
        "sendAt",
        "send",
        "folder",
    ] {
        let mut bad = clean.clone();
        bad[field] = Value::Null;
        assert!(
            serde_json::from_value::<Command>(wire(bad)).is_err(),
            "{field}"
        );
    }
    for command in [
        wire(json!({"mode":"inspect","id":"my-id"})),
        json!({"type":"saveDraft","confirmed":true,"review":"r","draft":clean}),
        json!({"type":"run","confirmed":true,"review":"r","action":"mail.draft"}),
        json!({"type":"mail.send","review":"r","confirmed":true}),
    ] {
        assert!(serde_json::from_value::<Command>(command).is_err());
    }
    assert_eq!(Plan::Save(content()).preview(), clean);
}

#[test]
fn r306_draft_creation_roundtrips_personal_storage_and_never_overwrites_a_preexisting_id() {
    let db = db();
    let data = content();
    let p = data.pending(ACCOUNT);
    let mut store = OrchestrationStore::open_in_memory("profile").unwrap();
    let calls = Cell::new(0);
    let result = create(
        ACCOUNT,
        &data,
        &p,
        || journal::prepare(&mut store, ACCOUNT, &p),
        |request| {
            calls.set(calls.get() + 1);
            Ok(host(&db, request))
        },
    )
    .unwrap();
    assert_eq!(result, Outcome::Saved);
    assert_eq!(calls.get(), 3);
    journal::finish(&mut store, ACCOUNT, &p, result).unwrap();
    let drafts = list_mail_drafts(&db, ACCOUNT).unwrap();
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].reply_context.is_none() && drafts[0].remote_draft_folder.is_none());
    assert_eq!(drafts[0].text_body, TEXT);
    assert_eq!(drafts[0].to, [TO]);
    assert!(list_mail_drafts(&db, "another").unwrap().is_empty());
    let before = db.total_changes();
    assert!(
        create(
            ACCOUNT,
            &data,
            &p,
            || panic!("existing draft"),
            |op| Ok(host(&db, op))
        )
        .is_err()
    );
    assert_eq!(db.total_changes(), before);
    assert!(journal::pending(&store, ACCOUNT).unwrap().is_none());
    assert!(journal::finish(&mut store, ACCOUNT, &p, result).is_err());
    assert!(journal::prepare(&mut store, ACCOUNT, &p).is_err());
}

#[test]
fn r306_unconfirmed_draft_retains_only_private_evidence_and_recovery_reads_without_writing() {
    let db = db();
    let data = content();
    for lost in [true, false] {
        let p = data.pending(ACCOUNT);
        let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
        let interrupted = create(
            ACCOUNT,
            &data,
            &p,
            || journal::prepare(&mut s, ACCOUNT, &p),
            |op| {
                if matches!(op, Draft::Save { .. }) {
                    if !lost {
                        host(&db, op);
                    }
                    Err(unavailable())
                } else {
                    Ok(host(&db, op))
                }
            },
        );
        assert!(interrupted.is_err());
        assert!(journal::pending(&s, ACCOUNT).unwrap().as_ref() == Some(&p));
        assert!(journal::pending(&s, "elsewhere").unwrap().is_none());
        assert!(journal::prepare(&mut s, ACCOUNT, &data.pending(ACCOUNT)).is_err());
        let evidence: String = s
            .conn
            .query_row(
                "SELECT request_id||args_hash||entity_ref||coalesce(receipt_json,'')||(
             SELECT group_concat(projection_json) FROM events) FROM idempotency_keys",
                [],
                |row| row.get(0),
            )
            .unwrap();
        for needle in [TO, SUBJECT, ACCOUNT, "First line"] {
            assert!(!evidence.contains(needle));
        }
        let before = db.total_changes();
        let check = inspect(ACCOUNT, &p, |op| {
            assert!(matches!(op, Draft::Get(_)));
            Ok(host(&db, op))
        })
        .unwrap();
        assert_eq!(
            check,
            if lost {
                Outcome::Missing
            } else {
                Outcome::Matched
            }
        );
        assert_eq!(db.total_changes(), before);
        assert!(journal::finish(&mut s, "elsewhere", &p, check).is_err());
        let mut wrong = p.clone();
        wrong.started += 1;
        assert!(journal::finish(&mut s, ACCOUNT, &wrong, check).is_err());
        journal::finish(&mut s, ACCOUNT, &p, check).unwrap();
        assert!(journal::pending(&s, ACCOUNT).unwrap().is_none());
        let retired: String = s
            .conn
            .query_row(
                "SELECT args_hash||coalesce(entity_ref,'') FROM idempotency_keys",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retired, "");
    }
}

#[test]
fn r306_draft_receipt_rejects_another_owner_hidden_effects_or_changes_between_reads() {
    let db = db();
    let data = content();
    let p = data.pending(ACCOUNT);
    let saved = host(
        &db,
        Draft::Save {
            id: p.id,
            to: TO,
            subject: SUBJECT,
            text: TEXT,
        },
    );
    for (field, val) in [
        ("id", json!("other")),
        ("accountId", json!("other")),
        ("password", json!("never")),
        ("updatedAt", json!(0)),
    ] {
        let mut bad = saved.clone();
        bad[field] = val;
        assert!(compare(ACCOUNT, &p, &bad).is_err());
    }
    for (field, val) in [
        ("subject", json!("Replaced")),
        ("to", json!([])),
        ("textBody", json!("x")),
        ("bcc", json!([TO])),
        ("htmlBody", json!("body")),
        ("remoteDraftUid", json!(1)),
        ("remoteDraftFolder", json!("Drafts")),
    ] {
        let mut changed = saved.clone();
        changed[field] = val;
        assert_eq!(compare(ACCOUNT, &p, &changed).unwrap(), Outcome::Changed);
        let mut calls = 0;
        assert!(
            inspect(ACCOUNT, &p, |_| {
                calls += 1;
                Ok(if calls == 1 {
                    saved.clone()
                } else {
                    changed.clone()
                })
            })
            .is_err()
        );
        let mut count = 0;
        assert!(
            create(
                ACCOUNT,
                &data,
                &p,
                || Ok(()),
                |_| {
                    count += 1;
                    Ok(match count {
                        1 => Value::Null,
                        2 => saved.clone(),
                        _ => changed.clone(),
                    })
                }
            )
            .is_err()
        );
    }
    assert!(
        create(
            ACCOUNT,
            &data,
            &p,
            || Err(denied()),
            |action| {
                assert!(matches!(action, Draft::Get(_)));
                Ok(Value::Null)
            }
        )
        .is_err()
    );
}

#[test]
fn r306_draft_preparation_and_audit_commit_together_and_lock_keeps_uncertain_evidence() {
    let owner = OrchestrationService::open_in_memory("fixture").unwrap();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let permission = Permission::new(Action::Draft, epoch, now_ms() + 60_000);
    let p = content().pending(ACCOUNT);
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
                Outcome::Saved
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
