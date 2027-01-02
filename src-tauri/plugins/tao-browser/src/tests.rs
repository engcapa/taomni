use super::*;
use crate::{browsing::*, downloads::*, egress::AppPolicy, runtime::*};
use sha2::{Digest, Sha256};
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use taomni_browser_routing::portable::Network;
use taomni_egress_forwarder::Route;
use tempfile::TempDir;

fn setup() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    (dir, session)
}
fn change(s: &Session, edit: Value) -> Value {
    json!({"identityId":s.settings.profile.default_id,"hostInstance":s.host_instance,
        "revision":s.revision,"edit":edit})
}
fn apply(s: &mut Session, edit: Value) {
    let params = change(s, edit);
    s.handle("browser/edit", params, || Ok(())).unwrap();
}
#[test]
fn manifest_and_host_stay_in_sync() {
    let manifest: Value = serde_json::from_str(include_str!("../module.json")).unwrap();
    assert_eq!(manifest["commands"], json!(METHODS));
    assert_eq!(
        manifest["permissions"],
        json!(["fs.dataDir", "network.egress"])
    );
    assert_eq!(
        manifest["platforms"],
        json!([
            "linux-aarch64",
            "windows-aarch64",
            "linux-x86_64",
            "windows-x86_64",
            "darwin-aarch64",
            "darwin-x86_64"
        ])
    );
    assert_eq!(manifest["status"], "stable");
    assert_eq!(manifest["minCoreVersion"], "0.6.16");
    assert_eq!(
        manifest["backupPaths"],
        json!(["plugins/tao-browser/data/preferences.json"])
    );
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    let (_, mut session) = setup();
    assert_eq!(session.state()["engine"], "blocked");
    for name in [
        "agent/start",
        "browser/launch",
        "browser/engine",
        "browser/download",
        "links/invoke",
    ] {
        assert!(session.handle(name, Value::Null, || Ok(())).is_err());
    }
}
#[test]
fn edits_are_atomic_cancellable_and_instance_bound() {
    let (dir, mut s) = setup();
    let original = s.state();
    let update = change(&s, json!({"action":"create","name":"Work"}));
    assert!(
        s.handle("browser/edit", update.clone(), || Err(RpcError::from_code(
            ErrorCode::RequestCancelled
        )))
        .is_err()
    );
    assert_eq!(s.state(), original);
    let path = dir.path().join("plugins/tao-browser/data/preferences.json");
    assert!(!path.exists());
    s.handle("browser/edit", update.clone(), || Ok(())).unwrap();
    assert!(s.handle("browser/edit", update, || Ok(())).is_err());
    assert_eq!(s.settings.profile.identities.len(), 2);
    assert_eq!(
        s.state()["settings"]["profile"]["defaultId"],
        original["settings"]["profile"]["defaultId"]
    );
    let mut reopened = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    assert_eq!(s.state()["settings"], reopened.state()["settings"]);
    assert!(
        reopened
            .handle(
                "browser/edit",
                change(&s, json!({"action":"clearBookmarks"})),
                || Ok(())
            )
            .is_err()
    );
    fs::write(&path, b"{}").unwrap();
    assert!(Session::open(&dir.path().canonicalize().unwrap()).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{}");
}
#[test]
fn reparse_or_hardlink_data_is_not_loaded() {
    let (dir, mut s) = setup();
    apply(&mut s, json!({"action":"create","name":"Work"}));
    let path = dir.path().join("plugins/tao-browser/data/preferences.json");
    fs::hard_link(&path, dir.path().join("another-owner")).unwrap();
    assert!(Session::open(&dir.path().canonicalize().unwrap()).is_err());
}
#[test]
fn direct_is_independent_and_custom_never_falls_back() {
    let (_dir, mut s) = setup();
    apply(&mut s, json!({"action":"network","mode":"custom"}));
    assert!(
        egress::resolve(
            &s.settings.profile.identities[0].preferences.network,
            || panic!()
        )
        .is_err()
    );
    apply(
        &mut s,
        json!({"action":"saveProxy","kind":"socks5","host":"proxy.test","port":1080}),
    );
    apply(&mut s, json!({"action":"network","mode":"none"}));
    apply(&mut s, json!({"action":"network","mode":"custom"}));
    apply(&mut s, json!({"action":"create","name":"Work"}));
    let all = &s.settings.profile.identities;
    assert!(matches!(
        egress::resolve(&all[0].preferences.network, || panic!()),
        Ok(Route::Proxy { port: 1080, .. })
    ));
    assert!(matches!(
        egress::resolve(&all[1].preferences.network, || panic!()),
        Ok(Route::Direct)
    ));
    assert!(egress::resolve(&Network::Application, || AppPolicy::Unavailable).is_err());
    assert!(matches!(
        egress::resolve(&Network::Application, || AppPolicy::Disabled),
        Ok(Route::Direct)
    ));
    assert!(
        egress::resolve(&Network::Application, || AppPolicy::Configured(
            Route::Direct
        ))
        .is_err()
    );
}
#[test]
fn addresses_are_checked_and_never_treated_as_a_commit() {
    let (_dir, mut s) = setup();
    for address in [
        "javascript:alert(1)",
        "file:///dir",
        "https://metadata.google.internal",
        "http://127.1:1980/",
        "http://[::1]:1980/",
        "http://tauri.localhost",
        "https://u:p@example.test",
        "https://169.254.169.254",
        "http://localhost:22",
        "javascript:1",
        "localhost:70000",
    ] {
        assert!(
            s.settings.resolve(address, None, None).is_err(),
            "{address}"
        );
    }
    for (input, expected) in [
        ("http://127.1", "http://127.0.0.1/"),
        ("http://[::1]", "http://[::1]/"),
        ("https://10.0.0.1", "https://10.0.0.1/"),
        ("localhost:3000/docs", "http://localhost:3000/docs"),
        ("[::1]:5173/", "http://[::1]:5173/"),
        ("192.168.1.1:81", "http://192.168.1.1:81/"),
        ("internal:8080", "http://internal:8080/"),
        ("nas/", "http://nas/"),
        ("https://studio.local:8443", "https://studio.local:8443/"),
        ("www.google.com", "https://www.google.com/"),
    ] {
        let (_, url) = s.settings.resolve(input, None, None).unwrap();
        assert_eq!(url.as_str(), expected);
        assert!(!taomni_browser_routing::public_web::accepts(&url));
        let (_, regular) = s.settings.resolve_page(input, None).unwrap();
        assert_eq!(regular, url);
    }
    let (_, url) = s.settings.resolve("café & tea", None, None).unwrap();
    assert_eq!(url.origin().ascii_serialization(), "https://www.bing.com");
    assert_eq!(url.path(), "/search");
    assert_eq!(url.query_pairs().next().unwrap().1, "café & tea");
    let invalid = change(
        &s,
        json!({"action":"search","template":"https://{query}.test/"}),
    );
    assert!(s.handle("browser/edit", invalid, || Ok(())).is_err());
    apply(
        &mut s,
        json!({"action":"search","template":"https://work.test/?q={query}"}),
    );
    let params = json!({"hostInstance":s.host_instance,"revision":s.revision,"ephemeral":true,"input":"private text"});
    let reply = s.handle("browser/resolve", params, || Ok(())).unwrap();
    assert_eq!(reply["identityId"], "private");
    assert_eq!(reply["origin"], "https://www.bing.com");
    let (_, customized) = s.settings.resolve("自定义", None, None).unwrap();
    assert_eq!(
        customized.origin().ascii_serialization(),
        "https://work.test"
    );
    assert!(!s.state().to_string().contains("private text"));
    for name in ["First", "Second"] {
        apply(
            &mut s,
            json!({"action":"bookmark","title":name,"url":"https://example.test"}),
        );
    }
    assert_eq!(s.settings.profile.identities[0].bookmarks.len(), 1);
    assert_eq!(
        s.settings.profile.identities[0].bookmarks[0].title,
        "Second"
    );
}

#[test]
fn handoff_is_one_shot_bounded_and_does_not_reroute_after_removal() {
    let (_dir, mut s) = setup();
    apply(&mut s, json!({"action":"create","name":"Work"}));
    let work = s.settings.profile.identities[1].id.clone();
    let mut rule = change(
        &s,
        json!({"action":"addRule","selector":{"kind":"exactHost","authority":"work.test"}}),
    );
    rule["identityId"] = json!(work);
    s.handle("browser/edit", rule, || Ok(())).unwrap();
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut params = json!({"requestId":"first","url":"https://work.test/","source":"terminal",
        "sourceWindow":"main","expiresAtMs":ms+25000});
    crate::pages::handoff_fixture(&mut s);
    let before = std::fs::read(s.store.data_path().join("preferences.json")).unwrap();
    let pending = s.handle("links/open", params.clone(), || Ok(())).unwrap();
    assert_eq!(
        pending,
        json!({"status":"reviewRequired","requestId":"first"})
    );
    assert_eq!(
        before,
        std::fs::read(s.store.data_path().join("preferences.json")).unwrap()
    );
    assert!(!s.store.data_path().join("local-policy-v1.json").exists());
    let mut review = change(&s, json!({"action":"network","mode":"none"}));
    review["identityId"] = json!(work);
    review["review"] = json!({"policyRevision":0,"routeRevision":0,"applicationRevision":"","tabs":0,"downloads":0});
    s.handle("browser/edit", review, || Ok(())).unwrap();
    let receipt = s.handle("links/open", params.clone(), || Ok(())).unwrap();
    assert!(s.handle("links/open", params.clone(), || Ok(())).is_err());
    let claim = json!({"operationId":receipt["operationId"]});
    assert_eq!(
        s.handle("links/claim", claim.clone(), || Ok(())).unwrap()["identityId"],
        work
    );
    assert!(s.handle("links/claim", claim, || Ok(())).is_err());
    params["requestId"] = json!("second");
    let mut remove = change(&s, json!({"action":"remove"}));
    remove["identityId"] = json!(work);
    s.handle("browser/edit", remove, || Ok(())).unwrap();
    assert!(s.handle("links/open", params, || Ok(())).is_err());
    let data = export(&s.settings.profile, None).unwrap();
    let (restored, _) = stage_restore(&data, false).unwrap();
    assert_ne!(restored.default_id, s.settings.profile.default_id);
    assert_eq!(
        restored.unavailable_targets[0],
        restored.rules[0].identity_id
    );
}

fn surface() -> (Surface, Owner, Document) {
    let owner = Owner {
        host: Uuid::new_v4(),
        generation: Uuid::new_v4(),
        window: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        route_revision: 1,
    };
    let mut s = Surface::new(owner.clone());
    assert!(s.visible(&owner, true));
    let url = "https://example.test/";
    let op = s.begin(&owner, url).unwrap();
    assert!(s.commit(op, url));
    let document = s.document("main", url).unwrap();
    (s, owner, document)
}
#[test]
fn transfer_has_one_input_owner_and_close_can_be_cancelled() {
    let (mut s, owner, doc) = surface();
    let now = Instant::now();
    let next = Uuid::new_v4();
    let transfer = s.prepare_transfer(&owner, next, now).unwrap();
    let r = s.request(&doc, Action::Popup, None, now).unwrap();
    assert!(!s.destination_ready(transfer, Uuid::new_v4(), now));
    assert!(s.input(&owner, 1));
    assert!(!s.input(&owner, 1));
    assert!(s.destination_ready(transfer, next, now));
    assert!(!s.input(&owner, 2));
    assert!(!s.decide(r, &doc, true, now));
    let latest = s.owner().clone();
    assert!(s.input(&latest, 1));
    assert!(s.request_close(&latest));
    assert!(s.before_unload(false));
    assert_eq!(s.phase(), runtime::Phase::Active);
    s.revoke();
    assert!(!s.input(&latest, 2));
    assert!(s.closed(&latest));
    assert_eq!(s.phase(), runtime::Phase::Closed);
}
#[test]
fn permissions_expire_and_are_consumed_once() {
    let (mut s, owner, doc) = surface();
    let now = Instant::now();
    let task = Uuid::new_v4();
    assert!(s.request(&doc, Action::Submit, Some(task), now).is_none());
    assert!(s.bind_task(&doc, task, 1, now));
    let req = s.request(&doc, Action::Submit, Some(task), now).unwrap();
    assert!(s.decide(req, &doc, true, now));
    assert!(s.consume(req, &doc, Action::Submit, Some(task), now));
    assert!(!s.consume(req, &doc, Action::Submit, Some(task), now));
    assert_eq!(s.issued(task).count(), 1);
    assert!(s.request(&doc, Action::Submit, Some(task), now).is_none());
    let exp = s.request(&doc, Action::Camera, None, now).unwrap();
    assert!(!s.decide(exp, &doc, true, now + Duration::from_secs(31)));
    let req = s.request(&doc, Action::Camera, None, now).unwrap();
    let op = s.begin(&owner, "https://next.test/").unwrap();
    assert!(!s.decide(req, &doc, true, now));
    assert!(!s.redirect(op, "file:///secret"));
    assert!(!s.commit(op, "https://next.test/"));
}

#[test]
fn private_and_post_pages_are_not_replayed() {
    let mut r = Records::default();
    let tab = Uuid::new_v4();
    let event = || Commit {
        context: Context::Ordinary,
        transition: Transition::New,
        tab,
        url: "https://work.test/",
        title: "Work",
        timestamp: 1,
        main_frame: true,
        successful: true,
        replayable_get: true,
    };
    r.commit(Commit {
        context: Context::Private,
        ..event()
    })
    .unwrap();
    assert!(r.visits().is_empty());
    r.commit(event()).unwrap();
    r.commit(Commit {
        transition: Transition::Reload,
        ..event()
    })
    .unwrap();
    assert_eq!(r.visits().len(), 1);
    assert!(r.restore(true, |_| false).is_err());
    assert_eq!(r.restore(true, |_| true).unwrap().len(), 1);
    r.commit(Commit {
        replayable_get: false,
        ..event()
    })
    .unwrap();
    assert!(r.restore(true, |_| true).unwrap().is_empty());
    r.clear();
    assert!(r.visits().is_empty());
}

fn response() -> Response<'static> {
    Response {
        status: 200,
        content_length: Some(6),
        content_range: None,
        etag: Some("\"asset\""),
        identity_encoding: true,
    }
}
#[test]
fn download_resume_rechecks_offsets_and_atomic_publication() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let manager = Manager::default();
    let id = Uuid::new_v4();
    let digest: [u8; 32] = Sha256::digest(b"abcdef").into();
    let start = |resume| {
        manager.begin(
            &root,
            id,
            [1; 32],
            true,
            resume,
            Some(digest),
            Box::new(|| {}),
        )
    };
    let mut first = start(false).unwrap();
    assert!(start(false).is_err());
    first.response(response()).unwrap();
    first.chunk(b"abc").unwrap();
    assert_eq!(first.progress().percent(), Some(50));
    first.pause().unwrap();
    let mut retry = start(true).unwrap();
    assert_eq!(
        retry.resume_headers().unwrap(),
        ("bytes=3-".into(), "\"asset\"")
    );
    assert_eq!(retry.response(response()), Err("download-restart"));
    drop(retry);
    let mut retry = start(true).unwrap();
    assert!(
        retry
            .response(Response {
                status: 206,
                content_length: Some(3),
                content_range: Some("bytes 2-5/6"),
                ..response()
            })
            .is_err()
    );
    drop(retry);
    let mut task = start(true).unwrap();
    task.response(Response {
        status: 206,
        content_length: Some(3),
        content_range: Some("bytes 3-5/6"),
        ..response()
    })
    .unwrap();
    task.chunk(b"def").unwrap();
    task.finish().unwrap();
    let target = root.join("out");
    fs::write(&target, b"keep").unwrap();
    assert!(task.publish(&target, |_| Ok(())).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"keep");
    task.publish(&root.join("other"), |_| Ok(())).unwrap();
    assert_eq!(fs::read(root.join("other")).unwrap(), b"abcdef");
}
#[test]
fn cancellation_stops_source_and_original_responses_leave_no_journal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let mut task = Manager::default()
        .begin(
            &root,
            Uuid::new_v4(),
            [0; 32],
            false,
            false,
            None,
            Box::new(move || flag.store(true, Ordering::Release)),
        )
        .unwrap();
    task.response(Response {
        content_length: None,
        ..response()
    })
    .unwrap();
    task.chunk(b"partial").unwrap();
    assert_eq!(task.progress().percent(), None);
    assert!(task.pause().is_err());
    assert!(stopped.load(Ordering::Acquire));
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn restart_requires_explicit_discard_and_never_overwrites_a_busy_artifact() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let manager = Manager::default();
    let id = Uuid::new_v4();
    let begin = |resume| {
        manager.begin(
            &root,
            id,
            [7; 32],
            true,
            resume,
            Some([0; 32]),
            Box::new(|| {}),
        )
    };
    let mut task = begin(false).unwrap();
    task.response(response()).unwrap();
    task.chunk(b"abc").unwrap();
    assert_eq!(
        manager.discard_partial(&root, id, [7; 32]),
        Err("download-busy")
    );
    task.pause().unwrap();
    for (status, etag) in [(416, Some("\"asset\"")), (206, Some("\"changed\""))] {
        let mut retry = begin(true).unwrap();
        assert_eq!(
            retry.response(Response {
                status,
                etag,
                content_range: Some("bytes 3-5/6"),
                content_length: Some(3),
                ..response()
            }),
            Err("download-restart")
        );
    }
    let mut retry = begin(true).unwrap();
    retry
        .response(Response {
            status: 206,
            content_range: Some("bytes 3-5/6"),
            content_length: Some(3),
            ..response()
        })
        .unwrap();
    retry.chunk(b"def").unwrap();
    assert_eq!(retry.finish(), Err("download-checksum"));
    assert!(retry.publish(&root.join("bad"), |_| Ok(())).is_err());
    drop(retry);
    assert!(begin(false).is_err());
    manager.discard_partial(&root, id, [7; 32]).unwrap();
    let mut fresh = begin(false).unwrap();
    fresh.response(response()).unwrap();
    fresh.chunk(b"abcdef").unwrap();
    assert_eq!(fresh.finish(), Err("download-checksum"));
    drop(fresh);
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn original_response_cannot_resume_or_publish_before_verification() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let manager = Manager::default();
    let id = Uuid::new_v4();
    let digest: [u8; 32] = Sha256::digest(b"original").into();
    let begin = || manager.original(&root, id, [2; 32], Some(digest), Box::new(|| {}));
    let first = begin().unwrap();
    fs::write(first.staging(), b"tampered").unwrap();
    assert!(first.complete(8, None).is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let original = begin().unwrap();
    let path = original.staging();
    fs::write(&path, b"original").unwrap();
    let mut ready = original.complete(8, Some(8)).unwrap();
    assert!(!path.exists());
    assert!(ready.resume_headers().is_none());
    assert_eq!(
        ready.publish(&root.join("out"), |_| Err("mark")),
        Err("mark")
    );
    assert!(!root.join("out").exists());
    ready.publish(&root.join("out"), |_| Ok(())).unwrap();
    assert_eq!(fs::read(root.join("out")).unwrap(), b"original");
}

#[test]
fn resetting_an_identity_only_forgets_its_own_proxy_and_cannot_restore_a_stale_draft() {
    let (dir, mut session) = setup();
    apply(
        &mut session,
        json!({"action":"saveProxy","kind":"http","host":"original.test","port":8080}),
    );
    apply(&mut session, json!({"action":"create","name":"Other"}));
    let other = session.settings.profile.identities[1].id.clone();
    let mut change_other = change(
        &session,
        json!({"action":"saveProxy","kind":"http","host":"other.test","port":8081}),
    );
    change_other["identityId"] = json!(other);
    session
        .handle("browser/edit", change_other, || Ok(()))
        .unwrap();
    let stale = change(&session, json!({"action":"network","mode":"custom"}));
    apply(&mut session, json!({"action":"resetNetwork"}));
    assert!(session.handle("browser/edit", stale, || Ok(())).is_err());
    let reopened = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    let main = &reopened.settings.profile.default_id;
    assert_eq!(reopened.state()["settings"]["custom"][main], Value::Null);
    assert_eq!(
        reopened.state()["settings"]["custom"][other]["host"],
        "other.test"
    );
    assert!(matches!(
        reopened.settings.profile.identities[0].preferences.network,
        Network::Direct
    ));
}
