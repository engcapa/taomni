use super::*;
use crate::{
    orchestration::{
        policy::SensitivityLabel,
        store::{OrchestrationStore, snapshot::Directory},
    },
    plugin::{LifecycleState, PluginRecord, agent_mail},
};
use rusqlite::Connection;
use std::sync::Weak;

pub(super) fn records() -> PluginRecord {
    let mut record: PluginRecord = serde_json::from_value(json!({
        "manifest":serde_json::from_str::<Value>(include_str!("../../../plugins/mail/module.json")).unwrap(),
        "state":"enabled","reason":null,"dataRetained":true
    })).unwrap();
    if cfg!(windows) {
        assert!(!agent_mail::supports(&record.manifest));
        record
            .manifest
            .entry
            .host
            .as_mut()
            .unwrap()
            .push_str(".exe");
    }
    record
}

#[test]
fn r280_plugin_reader_requires_the_live_local_mail_contract_and_enabled_state() {
    let record = records();
    for action in [Action::Contacts, Action::Subjects] {
        authority::validate(&record, action).unwrap();
    }
    authority::validate(&record, Action::Draft).unwrap();
    let mut no_draft = record.clone();
    no_draft
        .manifest
        .commands
        .remove(taomni_mail_api::LOCAL_DRAFTS);
    assert!(authority::validate(&no_draft, Action::Draft).is_err());
    authority::validate(&no_draft, Action::Contacts).unwrap();
    let mut disabled = record.clone();
    disabled.state = LifecycleState::Disabled;
    assert!(authority::validate(&disabled, Action::Contacts).is_err());
    for change in 0..14 {
        let mut m = record.manifest.clone();
        match change {
            0 => m.entry.host = None,
            1 => m.version = "0.1.61-rc".into(),
            2 => m.permissions.clear(),
            3 => {
                m.permissions.insert("network.egress".into());
            }
            4 => m.vault_fixed_keys.push("new".into()),
            5 => {
                m.commands.remove("mail_search_contacts");
            }
            6 => {
                m.commands.remove(taomni_mail_api::IMAP_MAILBOX_OWNER);
            }
            7 => m.entry.protocol = 2,
            8 => {
                m.entry.host = Some(if cfg!(windows) {
                    "taomni-plugin-mail".into()
                } else {
                    "taomni-plugin-mail.exe".into()
                })
            }
            9 => m.platforms.clear(),
            10 => m.entry.frontend = Some("frontend/other.js".into()),
            11 => m.removal_candidate = true,
            12 => m.min_core_version = Some("9.0.0".into()),
            _ => m.entry.host = Some("taomni-plugin-other".into()),
        }
        assert!(!agent_mail::supports(&m));
    }
    assert!(
        crate::orchestration::plugin_bridge::authorize_installed_plugin_command(
            &mut crate::orchestration::plugin_bridge::default_core_plugin_registry(),
            &[record],
            "mail",
            "mail.search",
            &["fs.dataDir".into()].into_iter().collect()
        )
        .is_err()
    );
}

#[test]
fn r280_local_grant_denies_egress_mixing_epoch_expiry_and_durable_query_text() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    for change in 0..6 {
        let mut permit = Permission::new(Action::Subjects, 3, 500);
        permit.authorize(&store, 3, 400).unwrap();
        assert!(permit.authorize(&store, 4, 400).is_err());
        assert!(permit.authorize(&store, 3, 500).is_err());
        match change {
            0 => permit.grant.worktree_root = Some("/tmp".into()),
            1 => {
                permit
                    .grant
                    .permitted_destinations
                    .insert("local:workspace".into());
            }
            2 => {
                permit.grant.actions.insert("worktree:read".into());
            }
            3 => {
                permit.grant.actions.insert("mail.send".into());
            }
            4 => {
                permit
                    .grant
                    .permitted_labels
                    .insert(SensitivityLabel::Public);
            }
            _ => {
                permit.grant.permitted_destinations = ["remote".into()].into_iter().collect();
            }
        }
        assert!(permit.authorize(&store, 3, 401).is_err());
    }
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let permit = Permission::new(Action::Contacts, epoch, now_ms() + 30_000);
    permit.audit(&owner, epoch).unwrap();
    let event: String = owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT projection_json FROM events WHERE event_type='domain.personal.read'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&event).unwrap(),
        json!({
            "action":"contacts.search","desktopOnly":true,"status":"authorized"
        })
    );
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(owner.capture_request_epoch(COMMAND).is_err());
    assert!(permit.audit(&owner, epoch).is_err());
}

fn profile() -> (tempfile::TempDir, std::path::PathBuf, Connection) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("p");
    let dir = Directory::create(&root).unwrap();
    let path = root.join("taomni.db");
    #[cfg(unix)]
    drop(dir.create_file(&path).unwrap());
    #[cfg(windows)]
    drop(taomni_profile_locks::windows_private_files::PrivateSqlite::open(&path, true).unwrap());
    drop(dir);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(r#"CREATE TABLE sessions(id TEXT,name TEXT,session_type TEXT,options_json TEXT,password TEXT);
      INSERT INTO sessions VALUES ('acct-1','Work','Mail','{"mailIncoming":"imap","mailAiEnabled":true,"mailStorageDirectory":"","mailCacheEnabled":true}','not-for-output'),
        ('acct-2','POP','Mail','{"mailIncoming":"pop3"}','x'),
        ('acct-3','Elsewhere','Mail','{"mailStorageDirectory":"custom"}','x'),
        ('acct-4','Blocked','Mail','{"mailAiEnabled":false}','x'),
        ('acct-5','Other','SSH','{}','x'),
        ('acct-6','Invalid','Mail','[','x'),
        ('acct-7','No cache','Mail','{"mailCacheEnabled":false}','x'),
        ('acct-8','Duplicate','Mail','{"mailIncoming":"imap","mailIncoming":"pop3"}','x');"#).unwrap();
    (temp, root, db)
}

#[test]
fn r280_account_selection_drops_private_options_and_rejects_aba_or_duplicate_names() {
    let (_temp, root, db) = profile();
    let catalog = Catalog::open(&root, 1).unwrap();
    let view = catalog.view();
    let key = view[0]["accountRef"].as_str().unwrap();
    assert_eq!(
        view,
        json!([{"name":"Work","accountRef":key,"calendar":false}])
    );
    assert!(catalog.get("acct-1").is_err());
    assert_eq!(catalog.get(key).unwrap().id.as_str(), "acct-1");
    assert!(Catalog::open(&root, 1).unwrap().get(key).is_err());
    drop(catalog.publish().unwrap());
    db.execute_batch(
        "UPDATE sessions SET name='Personal' WHERE id='acct-1';
        UPDATE sessions SET name='Work' WHERE id='acct-1';",
    )
    .unwrap();
    assert!(catalog.verify().is_err());
    assert!(catalog.publish().is_err());
    db.execute_batch("INSERT INTO sessions VALUES('other','work','Mail','{}','x');")
        .unwrap();
    assert!(Catalog::open(&root, 1).is_err());
}

#[cfg(unix)]
#[test]
fn r280_selection_rechecks_database_and_sidecar_ownership_at_publication() {
    let (_temp, root, _db) = profile();
    let catalog = Catalog::open(&root, 1).unwrap();
    std::os::unix::fs::symlink(root.join("unused"), root.join("taomni.db-wal")).unwrap();
    assert!(catalog.verify().is_err());
    assert!(Catalog::open(&root, 1).is_err());
}

#[test]
fn r280_request_rejects_hidden_methods_destinations_and_cross_operation_inputs() {
    for command in [
        json!({"type":"run","review":"x","confirmed":true,"query":"changed"}),
        json!({"type":"review","action":"mail.send","accountRef":"a","query":"ab"}),
        json!({"type":"accounts","destination":"worker"}),
        json!({"type":"clear","command":"mail_list_drafts"}),
    ] {
        assert!(
            serde_json::from_value::<Request>(
                json!({"context":"c","generation":"g","command":command})
            )
            .is_err()
        );
    }
    for text in [
        "",
        "a",
        "ab ",
        "a%b",
        "*?",
        "aa\nb",
        "password=value",
        "ab\u{2060}cd",
        "<b>",
        "https://x",
    ] {
        assert!(
            Search::new(Action::Contacts, text.into(), None, 1).is_err(),
            "{text}"
        );
    }
    for folder in [
        None,
        Some("a/../b"),
        Some("Inbox/*"),
        Some("bad\u{202e}section"),
    ] {
        assert!(Search::new(Action::Subjects, "hi".into(), folder.map(str::to_owned), 1).is_err());
    }
    assert!(Search::new(Action::Contacts, "hi".into(), Some("INBOX".into()), 1).is_err());
}

#[test]
fn r280_contact_results_are_literal_bounded_deduplicated_and_personal_only() {
    let search = Search::new(Action::Contacts, "Ann".into(), None, 1).unwrap();
    let contact = |name: &str, email: &str| {
        json!({"name":name,"email":email,"source":"addressBook",
        "score":400,"lastSeenAt":2012,"notes":"not visible"})
    };
    let hit = contact("ANN", "one@example.org");
    let page = search
        .project(
            "test",
            json!([
                hit,
                contact("Other", "unrelated@example.org"),
                contact("Ann token=foo", "two@example.org"),
                contact("Ann", "broken")
            ]),
            1,
        )
        .unwrap();
    assert_eq!(
        page,
        json!({"items":[{"name":"ANN","email":"one@example.org"}],"limited":true})
    );
    assert!(search.project("a", json!([hit, hit]), 1).is_err());
    assert!(search.project("a", Value::Array(vec![hit; 10]), 1).is_err());
    assert!(search.project("a", json!({"contacts":[]}), 1).is_err());
}

fn header(uid: u32, subject: &str) -> Value {
    json!({"accountId":"test","folder":"INBOX","uid":uid,"subject":subject,"dateTs":200,
        "to":[],"cc":[],"flags":[],"hasAttachments":false,"attachmentCount":0,"attachments":[],
        "bodyCached":true,"snippet":"secret","messageId":"private","references":["private"]})
}

#[test]
fn r280_subjects_require_exact_account_folder_order_and_never_return_unreviewed_headers() {
    let search = Search::new(Action::Subjects, "周报".into(), Some("INBOX".into()), 1).unwrap();
    let first = header(8, "第一周报");
    let mut removed = header(3, "周报");
    removed["flags"] = json!(["\\Deleted"]);
    let page = search
        .project(
            "test",
            json!([
                first,
                header(5, "unrelated"),
                header(4, "周报 token=foo"),
                removed
            ]),
            1,
        )
        .unwrap();
    assert_eq!(
        page,
        json!({"items":[{"subject":"第一周报"}],"limited":true})
    );
    assert!(search.project("other", json!([first]), 1).is_err());
    assert!(search.project("test", json!([first, first]), 1).is_err());
    assert!(
        search
            .project("test", json!([first, header(10, "周报")]), 1)
            .is_err()
    );
    let mut pages: Vec<_> = (1..=33).rev().map(|n| header(n, "周报")).collect();
    assert_eq!(
        search.project("test", json!(pages), 1).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        32
    );
    pages[32]["folder"] = json!("unapproved");
    assert!(search.project("test", json!(pages), 1).is_err());
}

#[test]
fn r280_selection_replacement_cancellation_and_mail_lifecycle_are_scoped() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let manager = &owner.personal_mail;
    let start = || {
        manager
            .open(Uuid::new_v4().to_string(), 1, Weak::new())
            .unwrap()
    };
    let old = start();
    let active = start();
    assert!(old.stop.is_cancelled());
    manager.clear(&old.id);
    assert!(manager.get(&active.id, 2).is_err());
    assert!(manager.get(&active.id, 1).is_ok());
    assert!(active.consume("missing", true).is_err());
    owner
        .on_plugin_disable_or_upgrade("other", now_ms())
        .unwrap();
    assert!(active.live());
    owner
        .on_plugin_disable_or_upgrade("mail", now_ms())
        .unwrap();
    assert!(!active.live());
    let active = start();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(!active.live());
    owner.on_vault_unlocked();
    assert!(manager.get(&active.id, 1).is_err());
}

#[tokio::test]
async fn r280_deny_replicas_wrong_window_generation_and_locked_vault_before_account_selection() {
    let (_temp, root, _db) = profile();
    let owner = Arc::new(OrchestrationService::open_persistent(&root, "g").unwrap());
    let request = |generation: &str| Request {
        generation: generation.into(),
        context: Uuid::new_v4().to_string(),
        command: Command::Accounts {},
    };
    let secondary = Arc::new(OrchestrationService::open_read_only(&root, "g").unwrap());
    for (service, window) in [(&owner, "main"), (&owner, "detached"), (&secondary, "main")] {
        assert_eq!(
            service.subscribe(window).unwrap().settings["personalMail"],
            false
        );
    }
    assert!(execute(secondary, "main", request("g")).await.is_err());
    assert!(execute(owner.clone(), "tools", request("g")).await.is_err());
    assert!(
        execute(owner.clone(), "main", request("old"))
            .await
            .is_err()
    );
    assert!(execute(owner.clone(), "main", request("g")).await.is_err());
    owner.on_vault_locked(now_ms()).unwrap();
    assert_eq!(
        execute(owner, "main", request("g")).await.unwrap_err().code,
        ErrorCode::VaultLocked
    );
}

#[test]
fn r291_calendar_selects_only_the_distinct_configured_session_and_omits_route_details() {
    let (_temp, root, db) = profile();
    let set = |options: &str| {
        db.execute(
            "UPDATE sessions SET options_json=?1 WHERE id='acct-1'",
            [options],
        )
        .unwrap()
    };
    set(r#"{"mailCalDavUrl":"https://calendar.example.test/"}"#);
    let catalog = Catalog::open(&root, 1).unwrap();
    let view = catalog.view();
    assert_eq!(view[0]["calendar"], true);
    assert!(!view.to_string().contains("example.test"));
    let selected = catalog
        .get(view[0]["accountRef"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        catalog.calendar_base(selected).unwrap().as_str(),
        "https://calendar.example.test/"
    );
    set(r#"{"mailCalDavUrl":"https://first/","mailCalDavUrl":"https://second/"}"#);
    assert!(catalog.calendar_base(selected).is_err());
    assert_eq!(
        Catalog::open(&root, 1).unwrap().view()[0]["calendar"],
        false
    );
}
