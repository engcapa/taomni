use super::*;
use crate::Session;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;
use uuid::Uuid;

fn fresh() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    (dir, session)
}

fn edit(s: &mut Session, action: Value) -> Result<Value, RpcError> {
    let params = json!({"identityId":s.settings.profile.default_id,
        "hostInstance":s.host_instance,"revision":s.revision,"edit":action});
    s.handle("browser/edit", params, || Ok(()))
}

fn prompt(revision: u64, value: &str) -> Value {
    json!({"action":"setSandboxPrompt","policyRevision":revision,"value":value})
}

#[test]
fn local_prompt_has_its_own_revision_and_never_enters_the_portable_profile() {
    let (root, mut s) = fresh();
    let path = s.store.data_path().join(FILE);
    let portable = s.store.data_path().join("preferences.json");
    assert!(!path.exists());
    assert_eq!(s.state()["networkStatus"]["sandboxPreference"], "always");
    edit(&mut s, json!({"action":"create","name":"Secondary"})).unwrap();
    let before = fs::read(&portable).unwrap();
    let result = edit(&mut s, prompt(0, "askEachLaunch")).unwrap();
    assert_eq!(result["revision"], 1);
    assert_eq!(result["networkStatus"]["policyRevision"], 1);
    assert_eq!(
        result["networkStatus"]["sandboxPreference"],
        "askEachLaunch"
    );
    assert_eq!(fs::read(&portable).unwrap(), before);
    let doc: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(
        doc,
        json!({"schema":1,"revision":1,"sandboxPrompt":"askEachLaunch","identities":{}})
    );
    assert!(edit(&mut s, prompt(0, "always")).is_err());
    for value in ["never", "disabled", "noSandbox", "diagnostic", ""] {
        assert!(edit(&mut s, prompt(1, value)).is_err());
    }
    for name in [
        "noSandbox",
        "launchId",
        "switches",
        "confirmed",
        "path",
        "grant",
    ] {
        let mut invalid = prompt(1, "always");
        invalid[name] = true.into();
        assert!(edit(&mut s, invalid).is_err());
    }
    edit(&mut s, json!({"action":"resetNetwork"})).unwrap();
    let reopened = Session::open(&root.path().canonicalize().unwrap()).unwrap();
    assert_eq!(
        reopened.state()["networkStatus"]["sandboxPreference"],
        "askEachLaunch"
    );
    for (_, status) in reopened.state()["networkStatus"]["identities"]
        .as_object()
        .unwrap()
    {
        assert_eq!(status["actualSandbox"], "notRunning");
        assert_eq!(status["effectiveRoute"], "notRunning");
        assert_eq!(status["reviewRequired"], true);
    }
}

#[test]
fn corrupted_or_redirected_local_policy_is_fail_closed_and_only_safe_repair_writes() {
    let (root, session) = fresh();
    let path = session.store.data_path().join(FILE);
    let root = root.path().canonicalize().unwrap();
    for doc in [
        json!({"schema":2,"revision":0,"sandboxPrompt":"askEachLaunch","identities":{}}),
        json!({"schema":1,"revision":0,"sandboxPrompt":"never","identities":{}}),
        json!({"schema":1,"revision":0,"sandboxPrompt":"askEachLaunch","identities":{},"noSandbox":true}),
        json!({"schema":1,"revision":0,"sandboxPrompt":"askEachLaunch","identities":{"private":{}}}),
        json!(null),
    ] {
        fs::write(&path, doc.to_string()).unwrap();
        let mut s = Session::open(&root).unwrap();
        assert!(s.local.repair_required);
        assert_eq!(s.state()["networkStatus"]["sandboxPreference"], "always");
        assert!(edit(&mut s, prompt(0, "askEachLaunch")).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), doc.to_string());
        edit(&mut s, prompt(0, "always")).unwrap();
        assert!(!s.local.repair_required);
    }
    fs::hard_link(&path, root.join("foreign")).unwrap();
    let mut s = Session::open(&root).unwrap();
    assert!(s.local.repair_required);
    assert!(edit(&mut s, prompt(0, "always")).is_err());
    assert!(s.local.repair_required);
}

#[test]
fn review_is_one_shot_bound_to_window_address_identity_and_route() {
    let (dir, mut s) = fresh();
    let window = Uuid::new_v4();
    let url = "https://example.org/";
    let id = s.settings.profile.default_id.clone();
    let issue = |s: &mut Session| {
        let item = s
            .preview_review(&id, url, Some(window), &Network::Direct)
            .unwrap()
            .unwrap();
        Uuid::parse_str(item["id"].as_str().unwrap()).unwrap()
    };
    let token = issue(&mut s);
    assert!(!s.store.data_path().join(FILE).exists());
    assert!(
        s.consume_review(&id, url, Uuid::new_v4(), Some(token), &Network::Direct)
            .is_err()
    );
    assert!(
        s.consume_review(&id, url, window, Some(token), &Network::Direct)
            .is_err()
    );
    let token = issue(&mut s);
    assert!(
        s.consume_review(
            &id,
            "https://other.example/",
            window,
            Some(token),
            &Network::Direct
        )
        .is_err()
    );
    let token = issue(&mut s);
    assert!(
        s.consume_review("private", url, window, Some(token), &Network::Direct)
            .is_err()
    );
    let token = issue(&mut s);
    edit(&mut s, prompt(0, "askEachLaunch")).unwrap();
    assert!(
        s.consume_review(&id, url, window, Some(token), &Network::Direct)
            .is_err()
    );
    let token = issue(&mut s);
    s.consume_review(&id, url, window, Some(token), &Network::Direct)
        .unwrap();
    assert!(
        s.consume_review(&id, url, window, Some(token), &Network::Direct)
            .is_err()
    );
    let root = dir.path().canonicalize().unwrap();
    let generation = s.local.generation;
    let restored = Session::leased(&root, Uuid::new_v4()).unwrap();
    assert_eq!(
        restored.state()["networkStatus"]["sandboxPreference"],
        "askEachLaunch"
    );
    assert_eq!(
        restored.state()["networkStatus"]["identities"][&id]["reviewRequired"],
        true
    );
    let mut s = Session::leased(&root, generation).unwrap();
    assert!(
        s.preview_review(&id, url, Some(window), &Network::Direct)
            .unwrap()
            .is_none()
    );
    let manual = Network::Manual {
        kind: taomni_browser_routing::portable::ProxyKind::Http,
        host: "proxy.test".into(),
        port: 3128,
    };
    assert!(
        s.preview_review(&id, url, Some(window), &manual)
            .unwrap()
            .is_some()
    );
    let before = fs::read(s.store.data_path().join(FILE)).unwrap();
    let review = s
        .preview_review("private", url, Some(window), &Network::Direct)
        .unwrap()
        .unwrap();
    let token = Uuid::parse_str(review["id"].as_str().unwrap()).unwrap();
    s.consume_review("private", url, window, Some(token), &Network::Direct)
        .unwrap();
    assert_eq!(fs::read(s.store.data_path().join(FILE)).unwrap(), before);
    assert!(
        s.preview_review("private", url, Some(window), &Network::Direct)
            .unwrap()
            .is_some()
    );
}

#[test]
fn revision_changes_only_for_affected_routes_and_credential_rotation_invalidates_review() {
    let (_dir, mut s) = fresh();
    let main = s.settings.profile.default_id.clone();
    edit(&mut s, json!({"action":"create","name":"Second"})).unwrap();
    let other = s.settings.profile.identities[1].id.clone();
    edit(&mut s, json!({"action":"network","mode":"app"})).unwrap();
    let observe = |s: &mut Session, stamp: &str| {
        s.handle(
            "browser/state",
            json!({"appSnapshot":{"revision":stamp,
            "network":{"mode":"manual","kind":"http","host":"proxy.test","port":8080},
            "authenticated":true}}),
            || Ok(()),
        )
        .unwrap()
    };
    observe(&mut s, "ab");
    let original = s.routes.binding(&Network::Application);
    s.local
        .accept(&s.store, &main, Risk::Proxy, original)
        .unwrap();
    assert_eq!(
        observe(&mut s, "ab")["networkStatus"]["identities"][&main]["reviewRequired"],
        false
    );
    let state = observe(&mut s, "cd");
    assert_eq!(
        state["networkStatus"]["identities"][&main]["reviewRequired"],
        true
    );
    assert_eq!(s.routes.revision(&main), 2);
    edit(&mut s, json!({"action":"rename","name":"Personal"})).unwrap();
    assert_eq!(s.routes.revision(&main), 2);
    assert_eq!(s.routes.revision(&other), 0);
}

#[test]
fn only_the_bound_identity_can_use_a_local_proxy_and_rotation_fails_closed() {
    let (root, mut s) = fresh();
    let id = s.settings.profile.default_id.clone();
    edit(&mut s, json!({"action":"create","name":"Other"})).unwrap();
    let other = s.settings.profile.identities[1].id.clone();
    let key = Uuid::new_v4();
    let projection = |owner: &str| {
        json!({"revision":"ab","network":{"mode":"direct"},
        "independent":{key.to_string():{"identityId":owner,"session":true,"authenticated":true,
        "revision":"1".repeat(64),"network":{"mode":"manual","kind":"http","host":"proxy.test","port":8080}}}})
    };
    let commit = |s: &mut Session, owner: &str| {
        s.handle("browser/edit",json!({
        "identityId":id,"hostInstance":s.host_instance,"revision":s.revision,
        "edit":{"action":"bindProxy","binding":key},"appSnapshot":projection(owner),
        "review":{"policyRevision":0,"routeRevision":0,"applicationRevision":"ab","tabs":0,"downloads":0}
    }),||Ok(()))
    };
    assert!(commit(&mut s, &other).is_err());
    let reply = commit(&mut s, &id).unwrap();
    assert_eq!(
        reply["networkStatus"]["identities"][&id]["diagnosticBlocked"],
        "authenticated-route"
    );
    let selected = Network::Reconfigure;
    assert!(matches!(
        s.routes.route_for(&s.settings, &id, &selected),
        Network::Manual { .. }
    ));
    assert_eq!(
        s.routes.route_for(&s.settings, &other, &selected),
        &selected
    );
    let disk = fs::read_to_string(s.store.data_path().join("preferences.json")).unwrap();
    assert!(!disk.contains("proxy.test") && !disk.contains("\"port\":"));
    assert!(!disk.contains("bindings") && !disk.contains(&key.to_string()));
    let portable: Settings = serde_json::from_str(&disk).unwrap();
    assert!(portable.bindings.is_empty());
    assert_eq!(
        portable.profile.identities[0].preferences.network,
        Network::Reconfigure
    );
    let mut forged = json!(portable);
    forged["bindings"] = json!({id.clone():key});
    assert!(serde_json::from_value::<Settings>(forged).is_err());
    assert_eq!(reply["settings"]["bindings"][&id], key.to_string());
    let root = root.path().canonicalize().unwrap();
    let reopened = Session::leased(&root, s.local.generation).unwrap();
    assert_eq!(reopened.settings.bindings.get(&id), Some(&key));
    let restored = Session::leased(&root, Uuid::new_v4()).unwrap();
    assert!(restored.settings.bindings.is_empty());
    let before = s.routes.revision(&id);
    for (app, keys) in [(true, vec![]), (false, vec![Uuid::new_v4()])] {
        s.handle(
            "browser/openPage",
            json!({"intent":"suspendRoutes","application":app,"bindings":keys}),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(s.routes.revision(&id), before);
    }
    s.handle(
        "browser/openPage",
        json!({"intent":"suspendRoutes","application":false,"bindings":[key]}),
        || Ok(()),
    )
    .unwrap();
    assert_eq!(s.routes.revision(&id), before + 1);
    assert_eq!(s.routes.route_for(&s.settings, &id, &selected), &selected);
    assert_eq!(s.routes.revision(&other), 0);
    edit(&mut s, json!({"action":"resetNetwork"})).unwrap();
    assert!(s.settings.bindings.is_empty());
    assert!(
        Session::leased(&root, s.local.generation)
            .unwrap()
            .settings
            .bindings
            .is_empty()
    );
}
