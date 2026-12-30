use super::*;
use crate::orchestration::{
    personal_mail::{COMMAND, Command as OwnerCommand, hosted},
    service::OrchestrationService,
    store::OrchestrationStore,
};

fn folders() -> Value {
    json!([{"accountId":"a","name":"INBOX","displayName":"Inbox",
        "flags":[],"uidValidity":42,"updatedAt":9}])
}

fn headers(count: u32) -> Value {
    Value::Array(
        (1..=count)
            .rev()
            .map(|n| {
                json!({
                    "accountId":"a","folder":"INBOX","uid":n,
                    "messageId":format!("mail-{n}@example.org"),
                    "subject":format!("Private header {n}"),"dateTs":1_690_000_000+n,
                    "from":{"name":"Private","address":"person@example.org"},"to":[],"cc":[],
                    "flags":[],"hasAttachments":true,"attachmentCount":2,
                    "attachments":[{"name":"records.pdf","contentType":"application/pdf","size":10},
                                   {"name":"notes.txt","contentType":"text/plain","size":25}],
                    "snippet":"Private preview","rawSize":840,"bodyCached":true,
                    "references":["old@example.org"],"receiptTo":"hidden@example.org"
                })
            })
            .collect(),
    )
}

fn reply(read: Read<'_>, headers: &Value) -> Result<Value> {
    match read {
        Read::Folders => Ok(folders()),
        Read::Subjects("INBOX") => Ok(headers.clone()),
        _ => panic!("only fixed cached headers and folders are expected"),
    }
}

fn prepare(headers: &Value) -> Result<(Source, Value)> {
    Source::prepare("a", "INBOX", 2, |request| reply(request, headers))
}

#[test]
fn r966_real_mime_cache_projects_only_declared_classes_positions_and_lengths() {
    use taomni_mail_storage::cache::{init_mail_tables, list_cached_folders, list_cached_messages};
    let db = rusqlite::Connection::open_in_memory().unwrap();
    init_mail_tables(&db).unwrap();
    hosted::attachment_info::seed(&db);
    let rows = list_cached_messages(&db, "default", "Evidence", 33, 0).unwrap();
    let folders = list_cached_folders(&db, "default").unwrap();
    let read = |request: Read<'_>| match request {
        Read::Folders => Ok(json!(folders)),
        Read::Subjects("Evidence") => Ok(json!(rows)),
        _ => panic!("unexpected transport"),
    };
    let (source, page) = Source::prepare("default", "Evidence", 1, read).unwrap();
    assert_eq!(source.choices.len(), 2);
    assert_eq!(page["items"][0]["attachmentCount"], 2);
    assert_eq!(page["items"][1]["attachmentCount"], 1);
    let result = source
        .details("default", "Evidence", &source.choices, 1, read)
        .unwrap();
    assert_eq!(
        result[0]["parts"],
        json!([
            {"position":1,"kind":"text","bytes":5},
            {"position":2,"kind":"png","bytes":68}
        ])
    );
    assert_eq!(
        result[1]["parts"],
        json!([{"position":1,"kind":"text","bytes":5}])
    );
    for text in [
        "example.org",
        "Hello",
        "Never disclose",
        "INBOX",
        "Private notes",
        "reports.txt",
        "picture.png",
        "text/plain",
        "image/png",
        "SGVsbG8",
        "Evidence",
    ] {
        assert!(!json!([page, result]).to_string().contains(text));
    }
    let search = Search::recent("Evidence".into(), 1).unwrap();
    let mut old = search.project("default", json!(rows), 1).unwrap();
    assert!(offer(&mut old, json!(rows)).unwrap().is_empty());
}

#[test]
fn r966_strict_projection_excludes_all_untrusted_attachment_strings_and_header_fields() {
    let data = headers(3);
    let (source, page) = prepare(&data).unwrap();
    assert_eq!(page["limited"], false);
    assert_eq!(page["items"].as_array().unwrap().len(), 3);
    assert_eq!(page["items"][0]["position"], 1);
    assert_eq!(page["items"][0]["sentAtMs"], 1_690_000_003_000i64);
    assert_eq!(page["items"][0].as_object().unwrap().len(), 4);
    let chosen = [source.choices[0].clone(), source.choices[2].clone()];
    let mut calls = vec![];
    let rows = source
        .details("a", "INBOX", &chosen, 2, |read| {
            calls.push(matches!(&read, Read::Subjects(_)));
            reply(read, &data)
        })
        .unwrap();
    assert_eq!(calls, vec![false, true, false, false, true, false]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["choice"], page["items"][0]);
    assert_eq!(rows[1]["choice"], page["items"][2]);
    assert_eq!(
        rows[1]["parts"],
        json!([
            {"position":1,"kind":"pdf","bytes":10},
            {"position":2,"kind":"text","bytes":25}
        ])
    );
    let shown = json!([page, rows]).to_string();
    for marker in [
        "Private",
        "@",
        "records.pdf",
        "notes.txt",
        "application/pdf",
        "text/plain",
        "person",
        "INBOX",
        "messageId",
        "snippet",
        "uid",
        "folder",
        "from",
        "header",
        "contentType",
    ] {
        assert!(!shown.contains(marker), "{marker}");
    }
}

#[test]
fn r966_unknown_sizes_parts_extensions_and_unsafe_names_exclude_the_entire_message() {
    for (name, value) in [
        ("name", Value::Null),
        ("name", json!("../records.pdf")),
        ("name", json!("a@b.pdf")),
        ("name", json!("name.pdf.exe")),
        ("name", json!("record.txt")),
        ("name", json!("record\u{202e}.pdf")),
        ("name", json!("token=abcdef.pdf")),
        ("name", json!("ftp://example.pdf")),
        ("name", json!("my.report.pdf")),
        ("name", json!("a\nx.pdf")),
        ("name", json!("b\\path.pdf")),
        ("contentType", Value::Null),
        ("contentType", json!("application/octet-stream")),
        ("contentType", json!("application/pdf;name=hidden")),
        ("contentType", json!("application/x-msdownload")),
        ("size", Value::Null),
        ("size", json!(0)),
        ("size", json!(67_108_865)),
        ("section", json!("2")),
        ("section", json!("")),
    ] {
        let mut data = headers(2);
        data[0]["attachments"][0][name] = value;
        let (_, page) = prepare(&data).unwrap();
        assert_eq!(page["limited"], true, "{name}");
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["position"], 2);
    }
    let mut data = headers(1);
    data[0]["attachments"][1] =
        json!({"name":"RECORDS.PDF","contentType":"application/pdf","size":1});
    assert!(prepare(&data).unwrap().0.choices.is_empty());
}

#[test]
fn r966_caches_must_agree_on_identity_order_body_state_counts_and_permissions() {
    for (name, value) in [
        ("hasAttachments", json!(false)),
        ("bodyCached", json!(false)),
        ("attachmentCount", json!(3)),
        ("rawSize", json!(30)),
        ("flags", json!(["\\draft"])),
        ("flags", json!(["\\DELETED"])),
        ("messageId", Value::Null),
        ("messageId", json!("bad@@id")),
        ("subject", json!("password=redacted")),
        ("attachments", json!([])),
        ("dateTs", Value::Null),
    ] {
        let mut data = headers(1);
        data[0][name] = value;
        let (source, page) = prepare(&data).unwrap();
        assert!(source.choices.is_empty(), "{name}");
        assert_eq!(page["limited"], true);
    }
    for (name, value) in [
        ("uid", json!(1)),
        ("uid", json!(0)),
        ("folder", json!("other")),
        ("accountId", json!("foreign")),
        ("text", json!("unexpected body")),
        ("dateTs", json!(1)),
        ("uid", json!(-1)),
    ] {
        let mut data = headers(2);
        data[0][name] = value;
        assert!(prepare(&data).is_err(), "{name}");
    }
    for key in ["messageId", "subject"] {
        let mut data = headers(2);
        data[1][key] = data[0][key].clone();
        assert!(prepare(&data).unwrap().0.choices.is_empty());
    }
}

#[test]
fn r966_recent_and_attachment_limits_are_explicit_and_include_the_overflow_boundary() {
    let mut data = headers(33);
    let (list, page) = prepare(&data).unwrap();
    assert_eq!(list.choices.len(), 8);
    assert_eq!(page["limited"], true);
    assert_eq!(page["items"][7]["position"], 8);
    data[32]["messageId"] = data[0]["messageId"].clone();
    let (_, page) = prepare(&data).unwrap();
    assert_eq!(page["items"][0]["position"], 2);
    assert!(prepare(&headers(34)).is_err());
    let mut many = headers(1);
    many[0]["attachmentCount"] = json!(9);
    many[0]["attachments"]=json!((0..9).map(|n|json!({
        "name":format!("sheet{n}.xlsx"),"contentType":"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "size":10
    })).collect::<Vec<_>>());
    assert!(prepare(&many).unwrap().0.choices.is_empty());
    many[0]["attachmentCount"] = json!(8);
    many[0]["attachments"].as_array_mut().unwrap().pop();
    assert_eq!(prepare(&many).unwrap().0.choices.len(), 1);
    many[0]["snippet"] = json!("s".repeat(1024 * 1024));
    assert!(prepare(&many).is_err());
}

#[test]
fn r966_a_modified_hidden_field_last_overflow_or_other_message_withdraws_the_entire_group() {
    let data = headers(33);
    let (list, _) = prepare(&data).unwrap();
    for step in 1..=6 {
        let mut call = 0;
        let output = list.details("a", "INBOX", &list.choices[..2], 2, |read| {
            call += 1;
            let folder = matches!(&read, Read::Folders);
            let mut value = reply(read, &data)?;
            if call == step {
                if folder {
                    value[0]["uidValidity"] = json!(43);
                } else {
                    value[32]["snippet"] = json!("changed overflow");
                }
            }
            Ok(value)
        });
        assert!(output.is_err(), "read {step}");
    }
    for path in [
        "/1/attachments/0/name",
        "/0/from/address",
        "/4/messageId",
        "/18/subject",
        "/0/receiptTo",
    ] {
        let mut sent = 0;
        let output = list.details("a", "INBOX", &list.choices[..2], 2, |read| {
            let mut value = reply(read, &data)?;
            if value[0].get("uid").is_some() {
                sent += 1;
                if sent == 2 {
                    *value.pointer_mut(path).unwrap() = json!("changed");
                }
            }
            Ok(value)
        });
        assert!(output.is_err(), "{path}");
    }
    for last in 1..=6 {
        let mut count = 0;
        assert!(
            list.details("a", "INBOX", &list.choices, 2, |read| {
                count += 1;
                if count == last {
                    return Err(denied());
                }
                reply(read, &data)
            })
            .is_err()
        );
        assert_eq!(count, last);
    }
}

#[test]
fn r966_second_consent_requires_the_review_account_folder_and_exact_ordered_choices() {
    let (source, page) = prepare(&headers(3)).unwrap();
    let item = &page["items"][0];
    let other = &page["items"][2];
    let base = json!({"accountRef":"a","sourceReview":"review","requestId":Uuid::new_v4().to_string(),
        "folder":"INBOX","confirmed":true,"choices":[item,other]});
    let context = Uuid::new_v4().to_string();
    let valid = |value: Value| {
        let decision: Decision = serde_json::from_value(value).unwrap();
        decision
            .check("a", "review", "INBOX", &context, &source)
            .is_ok()
    };
    assert!(valid(base.clone()));
    for (key, value) in [
        ("confirmed", json!(false)),
        ("accountRef", json!("other")),
        ("folder", json!("inbox")),
        ("sourceReview", json!("new")),
        ("requestId", json!(context)),
        ("requestId", item["messageRef"].clone()),
        ("choices", json!([])),
        ("choices", json!([other, item])),
        ("choices", json!([item, item])),
    ] {
        let mut attack = base.clone();
        attack[key] = value;
        assert!(!valid(attack), "{key}");
    }
    for (key, value) in [
        ("position", json!(2)),
        ("attachmentCount", json!(1)),
        ("sentAtMs", json!(1)),
        ("messageRef", json!(Uuid::new_v4().to_string())),
    ] {
        let mut attack = base.clone();
        attack["choices"][0][key] = value;
        assert!(!valid(attack), "{key}");
    }
}

#[test]
fn r966_header_only_permissions_cannot_read_a_body_invoke_a_contact_or_cross_an_account() {
    let other = Intent::Text(search("INBOX".into(), 1).unwrap());
    let intent = Intent::Attachments(search("INBOX".into(), 1).unwrap());
    assert!(!permitted(
        &intent,
        Action::Message,
        &Read::Subjects("INBOX")
    ));
    assert!(permitted(
        &other,
        Action::Message,
        &Read::Body {
            folder: "INBOX",
            uid: 1
        }
    ));
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    for action in [Action::AttachmentHeaders, Action::AttachmentMetadata] {
        assert_eq!(
            action.methods(),
            &["mail_list_cached_messages", "mail_list_cached_folders"]
        );
        assert!(permitted(&intent, action, &Read::Folders));
        assert!(permitted(&intent, action, &Read::Subjects("INBOX")));
        assert!(!permitted(&intent, action, &Read::Subjects("other")));
        assert!(!permitted(
            &intent,
            action,
            &Read::Body {
                folder: "INBOX",
                uid: 1
            }
        ));
        assert!(!permitted(&intent, action, &Read::Contacts("other")));
        assert!(!permitted(&other, action, &Read::Subjects("INBOX")));
        let mut grant = Permission::new(action, 3, 500);
        grant.authorize(&store, 3, 400).unwrap();
        assert!(grant.authorize(&store, 4, 400).is_err());
        assert!(grant.authorize(&store, 3, 500).is_err());
        grant.grant.actions.insert("mail.send".into());
        assert!(grant.authorize(&store, 3, 401).is_err());
    }
    for value in [
        "a@b",
        "/INBOX",
        "a/../b",
        "../other",
        "Reports.pdf",
        "path\\to",
        "*",
        "Sent/",
    ] {
        assert!(search(value.into(), 1).is_err(), "{value}");
    }
    assert!(search("项目/2026".into(), 1).is_ok());
}

#[test]
fn r966_personal_audit_keeps_the_decision_and_fixed_scope_only_and_lock_revokes_both() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    for (action, scope) in [
        (Action::AttachmentHeaders, "attachmentHeaders"),
        (Action::AttachmentMetadata, "attachmentMetadata"),
    ] {
        let grant = Permission::new(action, epoch, now_ms() + 60_000);
        grant.audit(&owner, epoch).unwrap();
        let event:String=owner.store_guard().unwrap().conn.query_row(
            "SELECT projection_json FROM events WHERE event_type='domain.personal.read' ORDER BY seq DESC LIMIT 1",
            [],|r|r.get(0)).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap(),
            json!({"action":action.name(),"status":"authorized","scope":scope,"desktopOnly":true})
        );
    }
    owner.on_vault_locked(now_ms()).unwrap();
    for action in [Action::AttachmentHeaders, Action::AttachmentMetadata] {
        let grant = Permission::new(action, epoch, now_ms() + 60_000);
        assert!(grant.audit(&owner, epoch).is_err());
    }
}

#[test]
fn r966_ipc_refuses_hidden_methods_nested_identity_fields_raw_ids_and_caller_grants() {
    let request = json!({"type":"review","folder":"INBOX","accountRef":"r"});
    let command = |request: Value| {
        serde_json::from_value::<OwnerCommand>(json!({"type":"attachmentInfo","request":request}))
    };
    assert!(command(request.clone()).is_ok());
    for field in [
        "uid",
        "host",
        "raw",
        "includeBody",
        "attachmentPath",
        "register",
        "action",
        "method",
        "section",
    ] {
        let mut malformed = request.clone();
        malformed[field] = json!("untrusted");
        assert!(command(malformed).is_err());
    }
    for field in ["name", "text", "email", "uid", "section", "path"] {
        let mut choice =
            json!({"position":1,"messageRef":"chosen","sentAtMs":100,"attachmentCount":1});
        choice[field] = json!("forbidden");
        assert!(
            command(
                json!({"type":"inspect","decision":{"sourceReview":"r","requestId":"id",
            "accountRef":"a","folder":"INBOX","choices":[choice],"confirmed":true}})
            )
            .is_err()
        );
    }
    for action in [
        "mail.read",
        "AttachmentHeaders",
        "AttachmentMetadata",
        "attachmentInfo",
    ] {
        assert!(
            serde_json::from_value::<OwnerCommand>(json!({"type":"review",
            "action":action,"accountRef":"x","folder":"INBOX","query":"abc"}))
            .is_err()
        );
    }
}
