use super::*;
use crate::orchestration::personal_mail::Command as OwnerCommand;

fn folders() -> Value {
    json!([{"accountId":"a","name":"INBOX","displayName":"Inbox","flags":[],"uidValidity":43,"updatedAt":11}])
}

fn headers(count: u32) -> Value {
    json!((1..=count).rev().map(|uid|json!({
        "accountId":"a","folder":"INBOX","uid":uid,"subject":format!("Public example {uid}"),
        "messageId":format!("letter-{uid}@example.org"),"dateTs":uid*10,"to":[],"cc":[],"flags":[],
        "hasAttachments":false,"attachmentCount":0,"attachments":[],
        "bodyCached":true,"snippet":"hidden metadata"
    })).collect::<Vec<_>>())
}

fn body(uid: u32) -> Value {
    json!({
        "accountId":"a","folder":"INBOX","uid":uid,"subject":format!("Public example {uid}"),
        "messageId":format!("letter-{uid}@example.org"), "source":"cache","cachedAt":111,
        "text":if uid%2==0 {"Local example\n河岸会议"} else {"A different detail"},
        "html":"<p>Do not render this text</p>","snippet":"private","attachments":[]
    })
}

fn prepare(data: Value) -> Result<(Source, Value)> {
    let search = Search::recent("INBOX".to_owned(), 1)?;
    Source::prepare(&search, "a", 1, stamp("a", "INBOX", folders())?, data)
}

fn read(request: &Read<'_>, data: &Value) -> Result<Value> {
    match request {
        Read::Subjects("INBOX") => Ok(data.clone()),
        Read::Folders => Ok(folders()),
        Read::Body {
            folder: "INBOX",
            uid,
        } => Ok(body(*uid)),
        _ => Err(denied()),
    }
}

fn keys(source: &Source) -> Vec<String> {
    source.messages.iter().map(|m| m.key.clone()).collect()
}

fn decision() -> Decision {
    Decision {
        account_ref: "selected".into(),
        source_review: "before".into(),
        request_id: Uuid::new_v4().to_string(),
        folder: "INBOX".into(),
        message_refs: vec!["selected-row".into()],
        query: "河岸".into(),
        confirmed: true,
    }
}

#[test]
fn r841_body_search_only_lists_eligible_cached_headers_and_never_relaxes_plain_title_search() {
    let mut data = headers(16);
    data[0]["flags"] = json!(["\\Draft"]);
    data[1]["hasAttachments"] = json!(true);
    data[2]["bodyCached"] = json!(false);
    data[3]["messageId"] = Value::Null;
    data[4]["subject"] = json!("Public example 11");
    data[6]["flags"] = json!(["\\Deleted"]);
    let (source, page) = prepare(data).unwrap();
    assert_eq!(source.messages.len(), 8);
    assert_eq!(page["items"].as_array().unwrap().len(), 8);
    assert_eq!(page["items"][0]["subject"], "Public example 9");
    assert_eq!(page["items"][7]["subject"], "Public example 2");
    assert_eq!(page["limited"], true);
    for field in [
        "hidden",
        "example.org",
        "uid",
        "INBOX",
        "flags",
        "bodyCached",
        "text",
    ] {
        assert!(!page.to_string().contains(field), "{field}");
    }
    for item in page["items"].as_array().unwrap() {
        assert_eq!(item.as_object().unwrap().len(), 2);
        assert!(Uuid::parse_str(item["messageRef"].as_str().unwrap()).is_ok());
    }
    assert!(prepare(headers(34)).is_err());
    let mut changed = headers(2);
    changed[1]["uid"] = json!(2);
    assert!(prepare(changed).is_err());
    assert!(Search::new(Action::Subjects, "".into(), Some("INBOX".into()), 1).is_err());
    for name in [
        "",
        "../box",
        "INBOX//draft",
        "INBOX/*",
        "vault:secret",
        "mail\n",
    ] {
        assert!(Search::recent(name.into(), 1).is_err(), "{name}");
    }
}

#[test]
fn r841_text_decision_only_reads_the_approved_subsequence_and_publishes_boolean_answers() {
    let h = headers(5);
    let (source, _) = prepare(h.clone()).unwrap();
    let ids = keys(&source);
    let select = [ids[1].clone(), ids[2].clone(), ids[4].clone()];
    let mut seen = Vec::new();
    let rows = source
        .matches("a", "INBOX", 1, &select, "河岸", |rpc| {
            if let Read::Body { uid, .. } = &rpc {
                seen.push(*uid);
            }
            read(&rpc, &h)
        })
        .unwrap();
    assert_eq!(seen, vec![4, 3, 1, 4, 3, 1]);
    assert_eq!(
        json!(rows),
        json!([
            {"messageRef":ids[1],"matched":true},
            {"messageRef":ids[2],"matched":false},
            {"messageRef":ids[4],"matched":false}
        ])
    );
    for query in [
        "local example",
        "Local.*",
        "Do not render",
        "hidden metadata",
        "Public example",
    ] {
        let rows = source
            .matches("a", "INBOX", 1, &select, query, |rpc| read(&rpc, &h))
            .unwrap();
        assert!(rows.iter().all(|item| item["matched"] == false));
    }
}

#[test]
fn r841_reordered_unknown_repeated_or_excess_targets_cannot_read_even_one_body() {
    let (source, _) = prepare(headers(10)).unwrap();
    let ids = keys(&source);
    let other = keys(&prepare(headers(10)).unwrap().0);
    for refs in [
        vec![],
        vec![ids[1].clone(), ids[0].clone()],
        vec![ids[1].clone(); 2],
        vec![other[0].clone()],
        vec![ids[0].clone(), "uid-1".into()],
        vec![ids[0].clone(); 9],
    ] {
        assert!(
            source
                .matches("a", "INBOX", 1, &refs, "specimen", |_| panic!("no IPC"))
                .is_err()
        );
    }
    assert_eq!(source.selected(&ids).unwrap().len(), 8);
}

#[test]
fn r841_rechecks_all_bodies_and_the_whole_header_page_before_publishing_any_hit() {
    let h = headers(5);
    let (source, _) = prepare(h.clone()).unwrap();
    let refs = keys(&source);
    for fault in [
        "body",
        "folder",
        "header",
        "uid",
        "subject",
        "missing",
        "date",
        "attachment",
        "revoke",
        "secret",
    ] {
        let (mut bodies, mut lists, mut epochs) = (0, 0, 0);
        let result = source.matches("a", "INBOX", 1, &refs[0..3], "Local", |rpc| {
            let mut value = read(&rpc, &h)?;
            match rpc {
                Read::Subjects(_) => {
                    lists += 1;
                    if fault == "header" && lists == 3 {
                        value[4]["snippet"] = json!("changed");
                    }
                }
                Read::Folders => {
                    epochs += 1;
                    if fault == "folder" && epochs == 6 {
                        value[0]["uidValidity"] = json!(44);
                    }
                }
                Read::Body { .. } => {
                    bodies += 1;
                    if bodies == 6 {
                        match fault {
                            "body" => value["text"] = json!("Different text, same result"),
                            "uid" => value["uid"] = json!(5),
                            "subject" => value["subject"] = json!("Other"),
                            "missing" => value["text"] = Value::Null,
                            "date" => value["cachedAt"] = json!(112),
                            "attachment" => value["attachments"] = json!([{}]),
                            "revoke" => return Err(denied()),
                            "secret" => value["text"] = json!("password=private"),
                            _ => {}
                        }
                    }
                }
                _ => panic!("unrelated RPC"),
            }
            Ok(value)
        });
        assert!(result.is_err(), "{fault}");
        assert_eq!(bodies, 6);
    }
}

#[test]
fn r841_body_search_requires_an_explicit_decision_for_this_folder_request_and_review() {
    let check = |v: &Decision| v.check("selected", "before", "INBOX", 1);
    check(&decision()).unwrap();
    for fault in [
        "account",
        "folder",
        "review",
        "approval",
        "malformed",
        "too-short",
        "too-long",
        "secret",
        "markup",
    ] {
        let mut v = decision();
        match fault {
            "account" => v.account_ref = "other".into(),
            "folder" => v.folder = "Sent".into(),
            "review" => v.source_review = "wrong".into(),
            "approval" => v.confirmed = false,
            "malformed" => v.request_id = "request".into(),
            "too-short" => v.query = "x".into(),
            "too-long" => v.query = "文".repeat(65),
            "secret" => v.query = "password=private".into(),
            _ => v.query = "<b>".into(),
        }
        assert!(check(&v).is_err(), "{fault}");
    }
    let mut raw = json!({"type":"textSearch","request":{"type":"find","decision":{
        "accountRef":"selected","sourceReview":"before","folder":"INBOX","messageRefs":["opaque"],
        "query":"Local","requestId":Uuid::new_v4().to_string(),"confirmed":true}}});
    assert!(serde_json::from_value::<OwnerCommand>(raw.clone()).is_ok());
    raw["request"]["decision"]["uid"] = json!(7);
    assert!(serde_json::from_value::<OwnerCommand>(raw).is_err());
    assert!(
        serde_json::from_value::<OwnerCommand>(json!({"type":"review",
        "action":"mail.read","accountRef":"selected","query":"needle","folder":"INBOX"}))
        .is_err()
    );
}
