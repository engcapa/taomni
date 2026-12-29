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
}
