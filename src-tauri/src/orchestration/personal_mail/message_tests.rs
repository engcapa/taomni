use super::*;
use crate::orchestration::personal_mail::{Command, projection::Search};
use crate::orchestration::store::OrchestrationStore;

fn folders() -> Value {
    json!([{"accountId":"a","name":"INBOX","displayName":"Inbox","flags":[],"uidValidity":43,"updatedAt":11}])
}
fn header() -> Value {
    json!({"accountId":"a","folder":"INBOX","uid":10,"subject":"River","dateTs":409,
        "messageId":"approved@example.org","to":[],"cc":[],"flags":[],"hasAttachments":false,
        "attachmentCount":0,"attachments":[],"snippet":"private metadata","bodyCached":true})
}
fn body() -> Value {
    json!({"accountId":"a","folder":"INBOX","uid":10,"subject":"River","messageId":"approved@example.org",
        "source":"cache","text":"Hello\nworld","cachedAt":321,"attachments":[],"snippet":"hidden",
        "html":"<img src='https://example.org'>"})
}
fn page() -> Value {
    json!({"items":[{"subject":"River"}],"limited":false})
}
fn selected() -> Message {
    offer(&mut page(), json!([header()]))
        .unwrap()
        .pop()
        .unwrap()
}

#[test]
fn r286_body_choice_is_separate_from_plain_search_and_bound_to_the_exact_header() {
    let search = Search::new(Action::Subjects, "River".into(), Some("INBOX".into()), 2).unwrap();
    let reply = json!([header()]);
    let mut page = search.project("a", reply.clone(), 2).unwrap();
    assert_eq!(page["items"][0], json!({"subject":"River"}));
    let message = offer(&mut page, reply.clone()).unwrap().pop().unwrap();
    assert_eq!(
        page["items"][0],
        json!({"subject":"River","messageRef":message.key})
    );
    assert!(!page.to_string().contains("private metadata"));
    message.current(reply.clone()).unwrap();
    for (field, value) in [
        ("uid", json!(11)),
        ("snippet", json!("altered")),
        ("accountId", json!("b")),
        ("folder", json!("Trash")),
        ("messageId", json!("other@example.org")),
        ("flags", json!(["\\Seen"])),
        ("subject", json!("other")),
        ("dateTs", json!(310)),
    ] {
        let mut edited = reply.clone();
        edited[0][field] = value;
        assert!(message.current(edited).is_err(), "{field}");
    }
}

#[test]
fn r286_duplicate_missing_or_unsafe_headers_never_offer_a_message() {
    for (field, value) in [
        ("messageId", Value::Null),
        ("messageId", json!("")),
        ("messageId", json!("no-id")),
        ("attachmentCount", json!(1)),
        ("hasAttachments", json!(true)),
        ("bodyCached", json!(false)),
        ("flags", json!(["\\Deleted"])),
        ("flags", json!(["\\Draft"])),
    ] {
        let mut row = header();
        row[field] = value;
        assert!(
            offer(&mut page(), json!([row])).unwrap().is_empty(),
            "{field}"
        );
    }
    for (field, value) in [("subject", "other"), ("messageId", "different@example.org")] {
        let mut row = header();
        row[field] = json!(value);
        row["uid"] = json!(11);
        assert!(
            offer(&mut page(), json!([row, header()]))
                .unwrap()
                .is_empty()
        );
    }
    let mut rows = vec![header(); 32];
    for (n, row) in rows.iter_mut().enumerate() {
        row["subject"] = json!(format!("other{n}"));
        row["messageId"] = json!(format!("{n}@example.org"));
    }
    rows.push(header());
    assert!(offer(&mut page(), Value::Array(rows)).unwrap().is_empty());
}

#[test]
fn r286_uid_validity_and_the_selected_folder_are_rechecked() {
    let first = stamp("a", "INBOX", folders()).unwrap();
    assert!(stamp("a", "Sent", folders()).is_err());
    assert!(stamp("b", "INBOX", folders()).is_err());
    let mut reply = folders();
    reply[0]["uidValidity"] = json!(44);
    assert_ne!(first, stamp("a", "INBOX", reply.clone()).unwrap());
    reply[0]["uidValidity"] = json!(0);
    assert!(stamp("a", "INBOX", reply).is_err());
    let duplicate = folders()[0].clone();
    assert!(stamp("a", "INBOX", json!([duplicate, duplicate])).is_err());
    let mut unavailable = folders();
    unavailable[0]["lastError"] = json!("failed");
    assert!(stamp("a", "INBOX", unavailable).is_err());
}

#[test]
fn r286_open_projects_only_bounded_plain_text_with_a_matching_envelope() {
    let message = selected();
    assert_eq!(
        message.text("a", "INBOX", body(), 2).unwrap().as_str(),
        "Hello\nworld"
    );
    for (field, value) in [
        ("accountId", json!("other")),
        ("folder", json!("Other")),
        ("uid", json!(9)),
        ("messageId", Value::Null),
        ("messageId", json!("other@example.org")),
        ("subject", json!("different")),
        ("source", json!("imap")),
        ("cachedAt", Value::Null),
        ("text", Value::Null),
        ("text", json!("a".repeat(MAX_TEXT + 1))),
        ("text", json!("a\u{202e}b")),
        ("text", json!("password=secret")),
        ("text", json!("<script>")),
        ("text", json!("https://example.org")),
    ] {
        let mut response = body();
        response[field] = value;
        assert!(message.text("a", "INBOX", response, 2).is_err(), "{field}");
    }
}

#[test]
fn r286_a_search_grant_cannot_be_reused_for_a_body_or_a_renderer_chosen_uid() {
    let mut grant = Permission::new(Action::Subjects, 1, 100);
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    grant.action = Action::Message;
    assert!(grant.authorize(&store, 1, 10).is_err());
    assert!(
        Permission::new(Action::Message, 1, 100)
            .authorize(&store, 1, 10)
            .is_ok()
    );
    for command in [
        json!({"type":"review","action":"mail.read","accountRef":"x","folder":"INBOX","query":"River"}),
        json!({"type":"review","action":"Candidates","accountRef":"x","folder":"INBOX","query":"River"}),
        json!({"type":"read","sourceReview":"s","messageRef":"m","confirmed":true,"uid":10}),
        json!({"type":"read","sourceReview":"s","messageRef":"m"}),
        json!({"type":"read","sourceReview":"s","messageRef":"m","confirmed":true,"folder":"Sent"}),
    ] {
        assert!(serde_json::from_value::<Command>(command).is_err());
    }
}

#[test]
fn r286_cached_mail_rows_preserve_the_signed_gate_fixture_identity_and_payload() {
    use taomni_mail_storage::cache::{
        get_cached_body, init_mail_tables, list_cached_folders, list_cached_messages,
    };
    let db = rusqlite::Connection::open_in_memory().unwrap();
    init_mail_tables(&db).unwrap();
    super::super::hosted::seed_cached_message(&db);
    let folders = list_cached_folders(&db, "default").unwrap();
    assert!(stamp("default", "INBOX", json!(folders)).is_ok());
    let rows = list_cached_messages(&db, "default", "INBOX", 33, 0).unwrap();
    let query = Search::new(Action::Subjects, "River".into(), Some("INBOX".into()), 1).unwrap();
    let mut page = query.project("default", json!(rows), 1).unwrap();
    let message = offer(&mut page, json!(rows)).unwrap().pop().unwrap();
    message.current(json!(rows)).unwrap();
    let body = get_cached_body(&db, "default", "INBOX", message.uid)
        .unwrap()
        .unwrap();
    let text = message.text("default", "INBOX", json!(body), 1).unwrap();
    assert_eq!(text.trim(), "Local specimen only");
}
