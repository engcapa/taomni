//! Disposable, synthetic checkout metadata and real in-process authorization.
//! No Git executable, file body reader, host account or CLI is used here.
use super::*;
use sessions::SELECTED_LIST;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
    time::Duration,
};

const DIR: &str = "public-manual";
const FILE: &str = "regular-file";
const POLICY: &str = "worker.directory.selected.v1";
const BODY: &str = "do not disclose this content";

fn directory(path: &std::path::Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn file(path: &std::path::Path) {
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap()
        .write_all(BODY.as_bytes())
        .unwrap();
}

fn fresh() -> (Fixture, String) {
    let f = Fixture::new(Scope::SelectedList);
    let sub = f.owner.subscribe("main").unwrap();
    assert_eq!(sub.settings["selectedDirectory"], true);
    let root = f.tree.join(DIR);
    directory(&root);
    for name in [
        "z.txt",
        "Alpha.c",
        "credentials.json",
        ".hidden",
        "notes token",
        "Private.md",
        "one.pem",
    ] {
        file(&root.join(name));
    }
    directory(&root.join("examples"));
    file(&root.join("examples/inside.txt"));
    (f, sub.subscription_id)
}

fn revision(f: &Fixture) -> String {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT CAST(revision AS TEXT) FROM tasks WHERE id=?1",
            [&f.task],
            |r| r.get(0),
        )
        .unwrap()
}

fn selection(f: &Fixture, sub: &str, step: Value) -> Value {
    json!({"type":"selectedList","selection":{
        "runId":f.lease.run_id,"revision":revision(f),"subscriptionId":sub,"step":step
    }})
}

fn folder(path: &str, kind: &str, maximum: u8) -> Value {
    json!({"type":"inspect","inspectNames":true,"folder":{"relative":path,"kind":kind,"maximum":maximum}})
}

fn inspect(f: &Fixture, sub: &str, step: Value) -> sessions::Result<Value> {
    f.command(selection(f, sub, step))
}

fn preview(f: &Fixture, sub: &str) -> Value {
    let view = inspect(f, sub, folder(DIR, FILE, 2)).unwrap();
    assert_eq!(view["status"], "review");
    assert_eq!(view["subscriptionId"], sub);
    assert_eq!(view["agentId"], "Codex");
    assert_eq!(view["revision"], revision(f));
    assert_eq!(view["taskId"], f.task);
    assert_eq!(view["runId"], json!(f.lease.run_id));
    assert_eq!(view["dispatchId"], json!(f.lease.dispatch_id));
    assert_eq!(view["folder"], folder(DIR, FILE, 2)["folder"]);
    assert_eq!(view["names"], json!(["Alpha.c", "z.txt"]));
    assert_eq!(view["digest"].as_str().unwrap().len(), 64);
    assert!(view["expiresAtMs"].as_i64().unwrap() > now_ms());
    for forbidden in [
        BODY,
        "credentials",
        "Private",
        "hidden",
        "inside.txt",
        "examples",
        "one.pem",
        "/tmp",
        "notes token",
    ] {
        assert!(!view.to_string().contains(forbidden));
    }
    view
}

fn consent(v: &Value) -> Value {
    json!({"type":"start","review":v["review"],"digest":v["digest"],"folder":v["folder"],
        "names":v["names"],"publicNames":true,"shareOnce":true})
}

fn start(f: &Fixture, sub: &str, v: &Value) -> String {
    let step = consent(v);
    let started = inspect(f, sub, step.clone()).unwrap();
    assert_eq!(started["status"], "started");
    assert_eq!(started["digest"], v["digest"]);
    assert_eq!(started["review"], v["review"]);
    assert!(started["expiresAtMs"].as_i64().unwrap() <= v["expiresAtMs"].as_i64().unwrap());
    assert!(started.get("names").is_none() && started.get("folder").is_none());
    assert!(inspect(f, sub, step).is_err());
    started["operationId"].as_str().unwrap().to_owned()
}

fn history(f: &Fixture, sub: &str) -> Value {
    let page = inspect(f, sub, json!({"type":"history"})).unwrap();
    assert_eq!(page["status"], "history");
    assert_eq!(page["subscriptionId"], sub);
    let rows = page["items"].clone();
    for forbidden in [DIR, BODY, "Alpha.c", "name", "review", "digest", "/tmp"] {
        assert!(!rows.to_string().contains(forbidden));
    }
    rows
}

async fn ready(f: &Fixture, sub: &str, id: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let page = history(f, sub);
            assert_eq!(page[0]["operationId"], id);
            if page[0]["state"] == "ready" {
                return;
            }
            assert_eq!(page[0]["state"], "reading", "{page}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn admit(f: &Fixture, sub: &str) -> String {
    let id = start(f, sub, &preview(f, sub));
    ready(f, sub, &id).await;
    id
}

fn claim(id: &str) -> Value {
    json!({"action":SELECTED_LIST,"operationId":id})
}
fn stop(id: &str) -> Value {
    json!({"type":"cancel","operationId":id})
}
fn result(id: &str) -> Value {
    json!({"action":SELECTED_LIST,"operationId":id,"kind":FILE,"names":["Alpha.c","z.txt"]})
}

fn fail(f: &Fixture, id: &str) {
    let response = f.invoke(claim(id));
    assert!(!response.ok && response.result.is_none());
}

fn no_op(f: &Fixture) {
    let count: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row("SELECT count(*) FROM worker_session_receipts", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn r1236_independent_directory_is_exclusive_without_the_old_unbounded_approval() {
    assert!(sessions::configured(SELECTED_LIST));
    assert!(sessions::single_plan("Codex", &[SELECTED_LIST.into()]).unwrap());
    assert!(sessions::single_plan("Taomni Built-in", &[SELECTED_LIST.into()]).is_err());
    for extra in [
        "fs.list",
        "fs.stat",
        "archive.list_public",
        "lsp.definition",
        "workspace.test",
        SELECTED_LIST,
    ] {
        assert!(sessions::single_plan("Codex", &[SELECTED_LIST.into(), extra.into()]).is_err());
    }
    let (f, sub) = fresh();
    let facts: (String,String,i64)=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT t.requested_scope_json,g.actions_json,(SELECT count(*) FROM settings WHERE key GLOB 'directory.plan.v1.*')
        FROM tasks t JOIN dispatches d ON d.id=t.active_dispatch_id JOIN grants g ON g.id=d.grant_set_id
        WHERE t.id=?1",[&f.task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(facts.2, 0);
    for permissions in [facts.0, facts.1] {
        let actual: Vec<String> = serde_json::from_str(&permissions).unwrap();
        assert_eq!(actual.len(), 2);
        assert!(
            actual.contains(&SELECTED_LIST.to_string())
                && actual.contains(&"worktree:read".to_string())
        );
    }
    for action in ["fs.list", "fs.stat"] {
        assert!(!f.invoke(json!({"action":action,"path":DIR})).ok);
    }
    preview(&f, &sub);
    assert_eq!(
        f.invoke(json!({"action":"session.list"})).result.unwrap(),
        json!({"items":[]})
    );
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_requires_an_owner_selection_before_any_name_is_disclosed() {
    let (f, sub) = fresh();
    for path in [
        "",
        "/",
        "..",
        "./",
        ".git",
        "credentials",
        "token.txt",
        "other",
        "docs/manual",
        "public-manual/",
        "x\\y",
        "foo..bar",
    ] {
        assert!(inspect(&f, &sub, folder(path, FILE, 8)).is_err(), "{path}");
    }
    for limit in [0, 1, 33, 255] {
        assert!(inspect(&f, &sub, folder(DIR, FILE, limit)).is_err());
    }
    let mut unchecked = folder(DIR, FILE, 2);
    unchecked["inspectNames"] = json!(false);
    assert!(inspect(&f, &sub, unchecked).is_err());
    for (name, extra) in [
        ("path", json!(".")),
        ("offset", json!(0)),
        ("review", json!("x")),
        ("all", json!(true)),
    ] {
        let mut step = folder(DIR, FILE, 2);
        step[name] = extra;
        let request = json!({"generation":"g","taskId":f.task,"dispatchId":f.lease.dispatch_id,
            "command":selection(&f,&sub,step)});
        assert!(serde_json::from_value::<sessions::Request>(request).is_err());
    }
    let bad = selection(&f, &sub, folder(DIR, "symlink", 1));
    assert!(
        serde_json::from_value::<sessions::Request>(json!({"generation":"g","taskId":f.task,
        "dispatchId":f.lease.dispatch_id,"command":bad}))
        .is_err()
    );
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_filters_links_and_hidden_names_without_authorizing_descent() {
    let (f, sub) = fresh();
    let root = f.tree.join(DIR);
    let outside = f.tree.join(INPUT);
    symlink(&outside, root.join("link.txt")).unwrap();
    fs::hard_link(&outside, root.join("alias.txt")).unwrap();
    symlink(&root, f.tree.join("alternate")).unwrap();
    assert!(inspect(&f, &sub, folder("alternate", FILE, 32)).is_err());
    preview(&f, &sub);
    let group = inspect(&f, &sub, folder(DIR, "directory", 1)).unwrap();
    assert_eq!(group["names"], json!(["examples"]));
    let id = start(&f, &sub, &group);
    ready(&f, &sub, &id).await;
    let value = f.invoke(claim(&id)).result.unwrap();
    assert_eq!(
        value,
        json!({"action":SELECTED_LIST,"operationId":id,"kind":"directory","names":["examples"]})
    );
    assert!(
        !f.invoke(json!({"action":"fs.list","path":"public-manual/examples"}))
            .ok
    );
}

#[tokio::test]
async fn r1236_directory_refuses_partial_pages_and_handles_empty_and_exact_limits() {
    let (f, sub) = fresh();
    for (dir, first, second) in [
        ("letters", "pass.md", "word.md"),
        ("digits", "12-34.txt", "56-78.txt"),
        ("pieces", "Pass", "wo_rd"),
    ] {
        let path = f.tree.join(dir);
        directory(&path);
        file(&path.join(first));
        let prior = inspect(&f, &sub, folder(dir, FILE, 2)).unwrap();
        assert_eq!(prior["names"], json!([first]));
        file(&path.join(second));
        assert!(inspect(&f, &sub, folder(dir, FILE, 2)).is_err());
        assert!(inspect(&f, &sub, consent(&prior)).is_err());
        directory(&path.join(first.to_owned() + ".group"));
        directory(&path.join(second.to_owned() + ".group"));
        if dir == "pieces" {
            assert!(inspect(&f, &sub, folder(dir, "directory", 2)).is_err());
        }
    }
    let path = f.tree.join("sample");
    directory(&path);
    let empty = inspect(&f, &sub, folder("sample", FILE, 32)).unwrap();
    assert_eq!(empty["names"], json!([]));
    let root = inspect(&f, &sub, folder(".", FILE, 1)).unwrap();
    assert_eq!(root["names"], json!([INPUT]));
    for i in 0..32 {
        file(&path.join(format!("release-{i:02}.txt")));
    }
    let page = inspect(&f, &sub, folder("sample", FILE, 32)).unwrap();
    assert_eq!(page["names"].as_array().unwrap().len(), 32);
    assert!(inspect(&f, &sub, folder("sample", FILE, 31)).is_err());
    file(&path.join("new.txt"));
    assert!(inspect(&f, &sub, folder("sample", FILE, 32)).is_err());
    assert!(inspect(&f, &sub, consent(&page)).is_err());
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_review_is_opaque_and_its_dismissal_rejects_delayed_start() {
    let (f, sub) = fresh();
    let first = preview(&f, &sub);
    let second = preview(&f, &sub);
    assert_ne!(first["digest"], second["digest"]);
    assert_ne!(first["review"], second["review"]);
    assert!(inspect(&f, &sub, consent(&first)).is_err());
    let dismissal = json!({"type":"dismiss","review":second["review"]});
    let result = inspect(&f, &sub, dismissal.clone()).unwrap();
    assert_eq!(result["status"], "dismissed");
    assert_eq!(result["review"], second["review"]);
    assert!(inspect(&f, &sub, dismissal).is_err());
    assert!(inspect(&f, &sub, consent(&second)).is_err());
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_never_accepts_another_count_kind_folder_digest_or_consent() {
    let (f, sub) = fresh();
    for (k, value) in [
        ("publicNames", json!(false)),
        ("shareOnce", json!(false)),
        ("digest", json!("0".repeat(64))),
        ("names", json!(["z.txt", "Alpha.c"])),
        ("names", json!(["Alpha.c"])),
        ("names", json!(["z.txt", "z.txt"])),
        ("folder", folder(".", FILE, 2)["folder"].clone()),
        ("folder", folder(DIR, "directory", 2)["folder"].clone()),
        ("folder", folder(DIR, FILE, 3)["folder"].clone()),
    ] {
        let v = preview(&f, &sub);
        let mut request = consent(&v);
        request[k] = value;
        assert!(inspect(&f, &sub, request).is_err(), "{k}");
    }
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_owner_endpoint_and_original_window_are_mandatory() {
    let (f, sub) = fresh();
    let original = selection(&f, &sub, folder(DIR, FILE, 2));
    assert!(
        f.request(original.clone())
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    assert!(
        sessions::execute_workspace(f.owner.clone(), "mobile", f.request(original.clone()))
            .await
            .is_err()
    );
    let detached = f.owner.subscribe("detached").unwrap().subscription_id;
    for (k, value) in [
        ("runId", "elsewhere"),
        ("revision", "0"),
        ("revision", "012"),
        ("revision", "999"),
        ("subscriptionId", &detached),
    ] {
        let mut wrong = original.clone();
        wrong["selection"][k] = json!(value);
        assert!(f.command(wrong).is_err(), "{k}");
    }
    let checked = preview(&f, &sub);
    assert!(
        f.command(json!({"type":"start","review":checked["review"],"confirmed":true}))
            .is_err()
    );
    assert!(
        f.command(json!({"type":"dismiss","review":checked["review"]}))
            .is_err()
    );
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(inspect(&f, &other, consent(&checked)).is_err());
    assert!(f.owner.unsubscribe(&sub));
    assert!(inspect(&f, &sub, consent(&checked)).is_err());
    no_op(&f);
}

#[tokio::test]
async fn r1236_directory_expired_preview_cannot_be_claimed_or_reissued() {
    let (f, sub) = fresh();
    let v = preview(&f, &sub);
    let dispatch = f.lease.dispatch_id.as_ref().unwrap();
    {
        let mut pending = f.owner.worker_sessions.reviews.lock().unwrap();
        let mut review = Arc::try_unwrap(pending.remove(dispatch).unwrap())
            .ok()
            .unwrap();
        review.expires = now_ms() - 1;
        pending.insert(dispatch.clone(), Arc::new(review));
    }
    assert!(inspect(&f, &sub, consent(&v)).is_err());
    no_op(&f);
    let newer = preview(&f, &sub);
    assert_ne!(newer["review"], v["review"]);
}

#[tokio::test]
async fn r1236_directory_metadata_and_registered_tree_are_checked_before_granting() {
    let (f, sub) = fresh();
    let view = preview(&f, &sub);
    directory(&f.tree.join(DIR).join("other"));
    assert!(inspect(&f, &sub, consent(&view)).is_err());
    let changed = preview(&f, &sub);
    fs::write(&f.head, format!("{}\n", "b".repeat(40))).unwrap();
    assert!(inspect(&f, &sub, consent(&changed)).is_err());
    fs::write(&f.head, format!("{BASE}\n")).unwrap();
    let link = f.tree.parent().unwrap().join("repo/.git/worktrees/wt/HEAD");
    let data = fs::read(&link).unwrap();
    let active = preview(&f, &sub);
    fs::rename(&link, link.with_extension("saved")).unwrap();
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(link)
        .unwrap()
        .write_all(&data)
        .unwrap();
    assert!(inspect(&f, &sub, consent(&active)).is_err());
    no_op(&f);
}

#[path = "selected_list_hosted.rs"]
mod hosted;
#[path = "selected_list_lifecycle.rs"]
mod lifecycle;
