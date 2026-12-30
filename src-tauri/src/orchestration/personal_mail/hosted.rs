//! Called exclusively by the signed Mail migration gate on a disposable
//! profile. Compiled in unit builds so this wiring cannot silently rot.
use super::*;
use std::path::Path;

pub(crate) fn seed_cached_message(db: &rusqlite::Connection) {
    use taomni_mail_storage::cache::{upsert_folder, upsert_message};
    let raw=b"Subject: River inquiry\r\nMessage-ID: <local-inquiry@example.org>\r\nContent-Type: text/plain\r\n\r\nLocal specimen only\r\n";
    let parsed = taomni_mail_storage::parse_body_message(
        "default",
        "INBOX",
        8,
        Some(raw.len() as u32),
        raw,
        raw.len(),
    );
    let folder = taomni_mail_api::message::MailFolder {
        account_id: "default".into(),
        name: "INBOX".into(),
        display_name: "INBOX".into(),
        uid_validity: Some(17),
        updated_at: 10,
        ..Default::default()
    };
    upsert_folder(db, &folder).unwrap();
    upsert_message(db, &parsed).unwrap();
    seed_agenda(db);
    attachment_info::seed(db);
}

pub(crate) fn seed_agenda(db: &rusqlite::Connection) {
    use taomni_mail_storage::agenda::{AgendaAction, AgendaState, EventDelta, MailAgendaEvent};
    let now = now_ms() / 1000;
    AgendaAction::Commit {
        state: AgendaState {
            base_url: Some("https://calendar.example.test/user/".into()),
            collection_url: Some("https://calendar.example.test/user/calendar/".into()),
            last_sync: Some(now - 1),
            last_error: None,
        },
        events: Some(EventDelta {
            replace_all: true,
            resources: vec![(
                "test.ics".into(),
                vec![MailAgendaEvent {
                    uid: "disposable-agenda-item".into(),
                    summary: "Sample event".into(),
                    location: Some("private room".into()),
                    start: Some(now + 5400),
                    end: Some(now + 9000),
                    ..Default::default()
                }],
            )],
        }),
    }
    .execute(db, "default")
    .unwrap();
}

pub(crate) fn exercise(registry: Arc<PluginRegistry>, _profile: &Path) {
    let installed = authority::installed(&registry, Action::Contacts).unwrap();
    let reader = Reader::bind(&registry, &installed).unwrap();
    {
        let permit = registry
            .admit_core_operation(
                OperationKind::ReadData,
                Instant::now() + Duration::from_secs(30),
            )
            .unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let search = Search::new(Action::Contacts, "legacy".into(), None, 1).unwrap();
        let read = |account: &str| {
            reader.query(
                &registry,
                account,
                search.read(),
                &permit,
                Instant::now() + Duration::from_secs(12),
                &Uuid::new_v4().to_string(),
                &stop,
                || true,
            )
        };
        let value = search
            .project("default", read("default").unwrap(), 1)
            .unwrap();
        assert_eq!(value["items"][0]["email"], "default@example.com");
        assert!(read("custom").is_err());
        stop.cancel();
        assert!(read("default").is_err());
    }
    #[cfg(unix)]
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(owner_lookup(registry.clone(), _profile));
    registry.set_enabled("mail", false).unwrap();
    assert!(reader.verify(&registry).is_err());
    registry.set_enabled("mail", true).unwrap();
    let fresh = Reader::bind(&registry, &installed).unwrap();
    fresh.verify(&registry).unwrap();
    assert!(reader.verify(&registry).is_err());
}

#[cfg(unix)]
async fn owner_lookup(registry: Arc<PluginRegistry>, profile: &Path) {
    use std::{fs, os::unix::fs::PermissionsExt};
    fs::set_permissions(profile, fs::Permissions::from_mode(0o700)).unwrap();
    let path = profile.join("taomni.db");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    // The v0.5 gate fixture supplies only migration columns. Add the modern
    // display label without copying any password to the lookup service.
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch("ALTER TABLE sessions ADD COLUMN name TEXT NOT NULL DEFAULT 'Fixture';")
        .unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(profile, "mail-fixture").unwrap());
    owner.attach_live_plugin_registry(registry);
    assert_eq!(
        owner.subscribe("main").unwrap().settings["personalMail"],
        true
    );
    assert_eq!(
        owner.subscribe("other").unwrap().settings["personalMail"],
        false
    );
    assert_eq!(
        owner.subscribe("main").unwrap().settings["personalDraft"],
        true
    );
    assert_eq!(
        owner.subscribe("other").unwrap().settings["personalDraft"],
        false
    );
    let context = Uuid::new_v4().to_string();
    let call = |command| {
        execute(
            owner.clone(),
            "main",
            Request {
                generation: "mail-fixture".into(),
                context: context.clone(),
                command,
            },
        )
    };
    let accounts = call(Command::Accounts {}).await.unwrap();
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 1);
    let preview = call(Command::Review {
        account_ref: accounts["accounts"][0]["accountRef"]
            .as_str()
            .unwrap()
            .to_owned(),
        action: Action::Subjects,
        query: "legacy".into(),
        folder: Some("INBOX".into()),
        prepare_body: false,
    })
    .await
    .unwrap();
    let request = || Command::Run {
        review: preview["review"].as_str().unwrap().to_owned(),
        confirmed: true,
    };
    let result = call(request()).await.unwrap();
    assert_eq!(result["page"]["items"], json!([{"subject":"legacy"}]));
    assert!(call(request()).await.is_err());
    let accounts = call(Command::Accounts {}).await.unwrap();
    let review = call(Command::Review {
        account_ref: accounts["accounts"][0]["accountRef"]
            .as_str()
            .unwrap()
            .to_owned(),
        action: Action::Subjects,
        query: "River".into(),
        folder: Some("INBOX".into()),
        prepare_body: true,
    })
    .await
    .unwrap();
    assert_eq!(review["prepareBody"], true);
    let source = review["review"].as_str().unwrap().to_owned();
    let page = call(Command::Run {
        review: source.clone(),
        confirmed: true,
    })
    .await
    .unwrap();
    assert!(!page.to_string().contains("Local specimen"));
    let message_ref = page["page"]["items"][0]["messageRef"]
        .as_str()
        .unwrap()
        .to_owned();
    let read = || Command::Read {
        source_review: source.clone(),
        message_ref: message_ref.clone(),
        confirmed: true,
    };
    let body = call(read()).await.unwrap();
    assert_eq!(body["text"].as_str().unwrap().trim(), "Local specimen only");
    assert!(body.get("html").is_none());
    assert!(call(read()).await.is_err());
    let accounts = call(Command::Accounts {}).await.unwrap();
    let account = &accounts["accounts"][0]["accountRef"];
    let text = |request: Value| {
        serde_json::from_value::<Command>(json!({"type":"textSearch","request":request})).unwrap()
    };
    let intent = call(text(
        json!({"type":"review","accountRef":account,"folder":"INBOX"}),
    ))
    .await
    .unwrap();
    assert_eq!(intent["scope"], "recentText");
    let list = call(text(
        json!({"type":"list","review":intent["review"],"confirmed":true}),
    ))
    .await
    .unwrap();
    assert!(!list.to_string().contains("specimen"));
    let candidate = list["page"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["subject"] == "River inquiry")
        .unwrap();
    let id = Uuid::new_v4().to_string();
    let find = || {
        text(json!({"type":"find","decision":{
            "sourceReview":intent["review"],"accountRef":account,"folder":"INBOX",
            "messageRefs":[candidate["messageRef"]],"query":"specimen","confirmed":true,"requestId":id,
        }}))
    };
    let matches = call(find()).await.unwrap();
    assert_eq!(
        matches["matches"],
        json!([{"messageRef":candidate["messageRef"],"matched":true}])
    );
    assert_eq!(matches["requestId"], id);
    for private in ["specimen", "River", "example.org", "INBOX", "Local sample"] {
        assert!(!matches.to_string().contains(private));
    }
    assert!(call(find()).await.is_err());
    let accounts = call(Command::Accounts {}).await.unwrap();
    assert_eq!(accounts["accounts"][0]["calendar"], true);
    let preview = call(Command::ReviewAgenda {
        account_ref: accounts["accounts"][0]["accountRef"]
            .as_str()
            .unwrap()
            .to_owned(),
        days: 1,
    })
    .await
    .unwrap();
    assert_eq!(preview["action"], "calendar.list");
    let run = || Command::Run {
        review: preview["review"].as_str().unwrap().to_owned(),
        confirmed: true,
    };
    let page = call(run()).await.unwrap();
    assert_eq!(page["page"]["items"][0]["title"], "Sample event");
    assert!(!page.to_string().contains("private room"));
    assert!(call(run()).await.is_err());
    attachment_info::exercise(owner.clone()).await;
    local_draft(owner.clone(), context.clone()).await;
    local_device::exercise(&owner, profile).await;
}

// The signed migration fixture has already adopted local drafts. Use a
// disposable address and verify both the new row and the old queued item.
#[cfg(unix)]
async fn local_draft(owner: Arc<OrchestrationService>, context: String) {
    let call = |command| {
        execute(
            owner.clone(),
            "main",
            Request {
                generation: "mail-fixture".into(),
                context: context.clone(),
                command,
            },
        )
    };
    let accounts = call(Command::Accounts {}).await.unwrap();
    let account_ref = accounts["accounts"][0]["accountRef"]
        .as_str()
        .unwrap()
        .to_owned();
    let status = || Command::DraftStatus {
        account_ref: account_ref.clone(),
    };
    assert_eq!(call(status()).await.unwrap()["pending"], false);
    let request = || Command::ReviewDraft {
        account_ref: account_ref.clone(),
        draft: draft::Input::Save {
            to: "fixture@example.test".into(),
            subject: "Local draft sample".into(),
            text: "Disposable draft only".into(),
        },
    };
    let review = call(request()).await.unwrap();
    let id = review["review"].as_str().unwrap().to_owned();
    assert_eq!(review["draft"]["subject"], "Local draft sample");
    assert_eq!(
        call(Command::DismissDraft { review: id.clone() })
            .await
            .unwrap()["dismissed"],
        true
    );
    let review = call(request()).await.unwrap();
    assert_ne!(review["review"], id);
    let save = || Command::SaveDraft {
        review: review["review"].as_str().unwrap().to_owned(),
        confirmed: true,
    };
    let result = call(save()).await.unwrap();
    assert_eq!(result["status"], "saved");
    assert!(!result.to_string().contains("fixture@example.test"));
    assert!(call(save()).await.is_err());
    let registry = owner.live_plugin_registry().unwrap();
    let rows = registry
        .invoke(
            taomni_mail_api::SLUG,
            "mail_list_drafts",
            json!({"accountId":"default"}),
        )
        .unwrap();
    let rows = rows.as_array().unwrap();
    let saved: Vec<_> = rows
        .iter()
        .filter(|row| row["subject"] == "Local draft sample")
        .collect();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["textBody"], "Disposable draft only");
    assert_eq!(saved[0]["to"], json!(["fixture@example.test"]));
    assert!(saved[0]["replyContext"].is_null());
    assert!(saved[0]["remoteDraftUid"].is_null());
    let prior = rows
        .iter()
        .find(|row| row["subject"] == "Legacy default draft")
        .unwrap();
    assert_eq!(prior["remoteDraftUid"], 9);
    assert_eq!(prior["replyContext"]["outbox"]["sendAt"], 4102444800_i64);
}

#[path = "hosted_attachments.rs"]
pub(super) mod attachment_info;

#[cfg(unix)]
#[path = "hosted_device.rs"]
mod local_device;
