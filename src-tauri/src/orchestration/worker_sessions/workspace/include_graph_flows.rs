//! In-process core, mounted only on temporary synthetic metadata. No Git,
//! compiler, listener, worker process, system service or personal project.
use super::*;
use sessions::INCLUDE_GRAPH;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
    time::Duration,
};

#[path = "include_graph_hosted.rs"]
mod hosted;
#[path = "include_graph_lifecycle.rs"]
mod lifecycle;

const ENTRY: &str = "main.cpp";
const SECOND: &str = "src/check.cpp";
const WRAPPER: &str = "src/adapter.hpp";
const LEAF: &str = "src/common/types.hpp";
const KIND: &str = "worker.workspace.include-graph.v1";
const TYPE: &str = "#pragma once\nstruct ResultType { int x; };\n";

fn directory(f: &Fixture, name: &str) {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(f.tree.join(name))
        .unwrap();
}

fn write(f: &Fixture, name: &str, content: &str) {
    fs::OpenOptions::new()
        .mode(0o600)
        .write(true)
        .truncate(true)
        .create(true)
        .open(f.tree.join(name))
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
}

fn fresh() -> (Fixture, String) {
    let f = Fixture::new(Scope::IncludeGraph);
    directory(&f, "src");
    directory(&f, "src/common");
    write(
        &f,
        ENTRY,
        "#include \"src/adapter.hpp\"\n#include \"src/common/types.hpp\"\nint example(){ return 7; }\n",
    );
    write(
        &f,
        SECOND,
        "#include \"common/types.hpp\"\nint check(){ return 9; }\n",
    );
    write(
        &f,
        WRAPPER,
        "#include \"common/types.hpp\"\nstruct Adapter { ResultType r; };\n",
    );
    write(&f, LEAF, TYPE);
    let sub = f.owner.subscribe("main").unwrap();
    assert_eq!(sub.settings["includeGraph"], true);
    (f, sub.subscription_id)
}

fn graph(f: &Fixture, sub: &str, step: Value) -> Value {
    let revision: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT CAST(revision AS TEXT) FROM tasks WHERE id=?1",
            [&f.task],
            |r| r.get(0),
        )
        .unwrap();
    json!({"type":"includeGraph","graph":{
        "runId":f.lease.run_id,"revision":revision,"subscriptionId":sub,"step":step
    }})
}

fn submit(f: &Fixture, sub: &str, step: Value) -> sessions::Result<Value> {
    f.command(graph(f, sub, step))
}

fn begin() -> Value {
    json!({"type":"begin","entries":[ENTRY,SECOND],"maximum":2,"inspectEntries":true})
}

fn read(view: &Value) -> Value {
    json!({"type":"read","review":view["review"],"digest":view["digest"],
        "ordinal":view["graph"]["files"].as_array().unwrap().len()+1,
        "relative":view["graph"]["pending"][0],"inspectHeader":true})
}

fn accept(view: &Value) -> Value {
    json!({"type":"start","review":view["review"],"digest":view["digest"],
        "graph":view["graph"],"publicGraph":true,"shareOnce":true})
}

fn dismiss(view: &Value) -> Value {
    json!({"type":"dismiss","review":view["review"]})
}
fn cancel(id: &str) -> Value {
    json!({"type":"cancel","operationId":id})
}
fn claim(id: &str) -> Value {
    json!({"action":INCLUDE_GRAPH,"operationId":id})
}
fn result(id: &str) -> Value {
    json!({"action":INCLUDE_GRAPH,"operationId":id,"entries":2,
        "links":[[3,4],[4],[4],[]],"impacts":[[1],[1,2]]})
}

fn preview(f: &Fixture, sub: &str) -> Value {
    let first = submit(f, sub, begin()).unwrap();
    assert_eq!(first["status"], "review");
    assert_eq!(first["agentId"], "Codex");
    assert_eq!(first["subscriptionId"], sub);
    assert_eq!(first["taskId"], f.task);
    assert_eq!(first["dispatchId"], json!(f.lease.dispatch_id));
    assert_eq!(first["runId"], json!(f.lease.run_id));
    assert_eq!(first["graph"]["files"].as_array().unwrap().len(), 2);
    assert_eq!(first["graph"]["pending"], json!([WRAPPER, LEAF]));
    assert_eq!(first["graph"]["links"], json!([[3, 4], [4]]));
    let middle = submit(f, sub, read(&first)).unwrap();
    assert!(submit(f, sub, read(&first)).is_err());
    assert_eq!(middle["graph"]["pending"], json!([LEAF]));
    assert_eq!(middle["graph"]["files"].as_array().unwrap().len(), 3);
    assert_ne!(middle["review"], first["review"]);
    assert_ne!(middle["digest"], first["digest"]);
    let last = submit(f, sub, read(&middle)).unwrap();
    assert_eq!(last["graph"]["links"], result("")["links"]);
    assert_eq!(last["graph"]["impacts"], result("")["impacts"]);
    assert_eq!(last["graph"]["pending"], json!([]));
    assert_eq!(last["expiresAtMs"], first["expiresAtMs"]);
    assert_eq!(last["graph"]["files"].as_array().unwrap().len(), 4);
    for (i, path) in [ENTRY, SECOND, WRAPPER, LEAF].iter().enumerate() {
        let file = &last["graph"]["files"][i];
        assert_eq!(file["relative"], *path);
        assert_eq!(file["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(
            file["bytes"],
            fs::metadata(f.tree.join(path)).unwrap().len()
        );
        assert_eq!(file.as_object().unwrap().len(), 3);
    }
    for private in ["ResultType", "example()", "return 7", "#include", "/tmp/"] {
        assert!(!last.to_string().contains(private));
    }
    last
}

fn start(f: &Fixture, sub: &str, view: &Value) -> String {
    let started = submit(f, sub, accept(view)).unwrap();
    assert_eq!(started["status"], "started");
    assert_eq!(started["digest"], view["digest"]);
    assert_eq!(started["review"], view["review"]);
    assert_eq!(started["expiresAtMs"], view["expiresAtMs"]);
    assert!(started.get("graph").is_none());
    assert!(submit(f, sub, accept(view)).is_err());
    started["operationId"].as_str().unwrap().to_owned()
}

fn history(f: &Fixture, sub: &str) -> Value {
    let view = submit(f, sub, json!({"type":"history"})).unwrap();
    assert_eq!(view["status"], "history");
    let items = &view["items"];
    for secret in [
        ENTRY, LEAF, WRAPPER, SECOND, "links", "impacts", "sha256", "review", "digest", "/tmp/",
    ] {
        assert!(!items.to_string().contains(secret));
    }
    items.clone()
}

async fn ready(f: &Fixture, sub: &str, id: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let items = history(f, sub);
            assert_eq!(items[0]["operationId"], id);
            if items[0]["state"] == "ready" {
                return;
            }
            assert_eq!(items[0]["state"], "reading", "{items}");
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

fn fail(f: &Fixture, id: &str) {
    let response = f.invoke(claim(id));
    assert!(!response.ok && response.result.is_none());
}

#[tokio::test]
async fn r1266_include_graph_is_an_exclusive_linux_plan_without_build_or_file_read() {
    assert!(sessions::configured(INCLUDE_GRAPH));
    assert!(sessions::single_plan("Codex", &[INCLUDE_GRAPH.into()]).unwrap());
    assert!(sessions::single_plan("Taomni Built-in", &[INCLUDE_GRAPH.into()]).is_err());
    for other in [
        "fs.list",
        "fs.list_selected",
        "lsp.rename",
        "lsp.references",
        "workspace.test",
        INCLUDE_GRAPH,
    ] {
        assert!(sessions::single_plan("Codex", &[INCLUDE_GRAPH.into(), other.into()]).is_err());
    }
    let (f, sub) = fresh();
    let (scope,destinations):(String,String)=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT t.requested_scope_json,g.destinations_json FROM tasks t
         JOIN dispatches d ON d.id=t.active_dispatch_id JOIN grants g ON g.id=d.grant_set_id WHERE t.id=?1",
         [&f.task],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&scope).unwrap(),
        json!(["worktree:read", INCLUDE_GRAPH])
    );
    assert_eq!(
        serde_json::from_str::<Value>(&destinations).unwrap(),
        json!(["local:workspace", "local:include-graph"])
    );
    assert!(!f.invoke(json!({"action":"fs.list","path":"."})).ok);
    let request = graph(&f, &sub, begin());
    assert!(
        sessions::execute_workspace(f.owner.clone(), "detached", f.request(request.clone()))
            .await
            .is_err()
    );
    assert!(
        f.request(request)
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    assert!(history(&f, &sub).as_array().unwrap().is_empty());
}

#[tokio::test]
async fn r1266_include_graph_keeps_directory_and_language_commands_disjoint() {
    let f = Fixture::new(Scope::SelectedList);
    let sub = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(submit(&f, &sub, begin()).is_err());
    assert!(submit(&f, &sub, json!({"type":"history"})).is_err());
    let (f, sub) = fresh();
    let first = submit(&f, &sub, begin()).unwrap();
    assert!(submit(&f, &sub, begin()).is_err());
    let mut payload = graph(&f, &sub, dismiss(&first));
    payload["graph"]["step"] = json!({"type":"dismiss","review":first["review"]});
    assert!(
        f.command(json!({"type":"selectedList","selection":payload["graph"]}))
            .is_err()
    );
    assert!(
        f.command(json!({"type":"dismiss","review":first["review"]}))
            .is_err()
    );
    assert!(
        f.command(json!({"type":"start","review":first["review"],"confirmed":true}))
            .is_err()
    );
    assert_eq!(
        submit(&f, &sub, dismiss(&first)).unwrap()["status"],
        "dismissed"
    );
    assert!(submit(&f, &sub, dismiss(&first)).is_err());
}

#[tokio::test]
async fn r1266_include_graph_limits_entry_set_relative_names_controls_and_budget() {
    let (f, sub) = fresh();
    for invalid in [
        json!([]),
        json!([ENTRY]),
        json!([ENTRY, ENTRY]),
        json!([ENTRY, "Main.cpp"]),
        json!([ENTRY, "../check.cpp"]),
        json!([ENTRY, "src//check.cpp"]),
        json!([ENTRY, "/src/check.cpp"]),
        json!([ENTRY, ".git/a.cpp"]),
        json!([ENTRY, "key.h"]),
        json!([ENTRY, "secrets.cpp"]),
        json!([ENTRY, SECOND, "a.cpp", "b.cpp", "c.cpp"]),
    ] {
        let mut step = begin();
        step["entries"] = invalid;
        assert!(submit(&f, &sub, step).is_err());
    }
    for maximum in [0, 1, 9] {
        let mut step = begin();
        step["maximum"] = json!(maximum);
        assert!(submit(&f, &sub, step).is_err());
    }
    let mut denied = begin();
    denied["inspectEntries"] = json!(false);
    assert!(submit(&f, &sub, denied).is_err());
    let mut unknown = graph(&f, &sub, begin());
    unknown["graph"]["step"]["flags"] = json!(["-I/tmp"]);
    assert!(
        serde_json::from_value::<sessions::Request>(json!({"generation":"g","taskId":f.task,
        "dispatchId":f.lease.dispatch_id,"command":unknown}))
        .is_err()
    );
}

#[tokio::test]
async fn r1266_include_graph_does_not_probe_missing_header_until_its_exact_review() {
    let (f, sub) = fresh();
    fs::remove_file(f.tree.join(LEAF)).unwrap();
    let first = submit(&f, &sub, begin()).unwrap();
    assert_eq!(first["graph"]["pending"][1], LEAF);
    let middle = submit(&f, &sub, read(&first)).unwrap();
    assert!(submit(&f, &sub, read(&middle)).is_err());
    assert!(submit(&f, &sub, read(&middle)).is_err());
    assert!(submit(&f, &sub, accept(&middle)).is_err());
    assert!(history(&f, &sub).as_array().unwrap().is_empty());
}

#[tokio::test]
async fn r1266_include_graph_rejects_partial_approval_reordered_paths_and_substitute_digest() {
    let (f, sub) = fresh();
    for field in ["ordinal", "relative", "digest", "partial"] {
        let first = submit(&f, &sub, begin()).unwrap();
        let mut request = read(&first);
        match field {
            "ordinal" => request["ordinal"] = json!(4),
            "relative" => request["relative"] = json!(LEAF),
            "digest" => request["digest"] = json!("0".repeat(64)),
            _ => request = accept(&first),
        }
        assert!(submit(&f, &sub, request).is_err());
        assert!(submit(&f, &sub, read(&first)).is_err());
    }
}

#[tokio::test]
async fn r1266_include_graph_rejects_case_aliases_unsupported_syntax_and_unsafe_directives() {
    let (f, sub) = fresh();
    for input in [
        "#include <string>",
        "#include \"../bad.hpp\"",
        "#include HEADER",
        "#include \"src/secret.hpp\"",
        "#include \"/outside.hpp\"",
        "#include \"src//file.hpp\"",
        "#include \"SRC/wrapper.hpp\"",
        "#include \"src/adapter.hpp\"\n#include \"src/adapter.hpp\"",
        "#include \"src/adapter.hpp\"\n#define read 1",
        "#include \"src/adapter.hpp\"\nimport x;",
        "#include \"src/adapter.hpp\"\nconst char *token = \"private-value\";",
    ] {
        write(&f, ENTRY, &format!("{input}\nint example(){{return 0;}}\n"));
        assert!(submit(&f, &sub, begin()).is_err(), "{input}");
    }
}

#[tokio::test]
async fn r1266_include_graph_rejects_shared_header_cycles_and_unguarded_diamond() {
    for body in [
        "int value();\n",
        "#pragma once\n#include \"types.hpp\"\nint code();\n",
    ] {
        let (f, sub) = fresh();
        write(&f, LEAF, body);
        let v = submit(&f, &sub, begin()).unwrap();
        let v = submit(&f, &sub, read(&v)).unwrap();
        assert!(submit(&f, &sub, read(&v)).is_err());
    }
    let (f, sub) = fresh();
    write(
        &f,
        WRAPPER,
        "#pragma once\n#include \"bridge.hpp\"\nint first();\n",
    );
    write(
        &f,
        "src/bridge.hpp",
        "#pragma once\n#include \"adapter.hpp\"\nint other();\n",
    );
    let mut initial = begin();
    initial["maximum"] = json!(3);
    let v = submit(&f, &sub, initial).unwrap();
    let v = submit(&f, &sub, read(&v)).unwrap();
    let v = submit(&f, &sub, read(&v)).unwrap();
    assert!(submit(&f, &sub, read(&v)).is_err());
}

#[tokio::test]
async fn r1266_include_graph_requires_one_connected_component_even_for_valid_files() {
    let (f, sub) = fresh();
    write(
        &f,
        ENTRY,
        "#include \"src/adapter.hpp\"\nint main(){return 0;}\n",
    );
    write(&f, WRAPPER, "struct Adapter {};\n");
    let v = submit(&f, &sub, begin()).unwrap();
    let v = submit(&f, &sub, read(&v)).unwrap();
    assert!(submit(&f, &sub, read(&v)).is_err());
}

#[tokio::test]
async fn r1266_include_graph_handles_four_entries_eight_headers_and_shared_transitive_impact() {
    let (f, sub) = fresh();
    let mut entries = Vec::new();
    for n in 0..4 {
        let name = format!("e{n}.cpp");
        write(
            &f,
            &name,
            &format!("#include \"api{n}.h\"\nint value{n}();\n"),
        );
        entries.push(name);
    }
    for n in 0..8 {
        let dependency = if n == 7 {
            String::new()
        } else {
            format!("#include \"api{}.h\"\n", n + 1)
        };
        write(
            &f,
            &format!("api{n}.h"),
            &format!("{dependency}int api{n}();\n"),
        );
    }
    let mut v = submit(
        &f,
        &sub,
        json!({"type":"begin","entries":entries,"maximum":8,"inspectEntries":true}),
    )
    .unwrap();
    for _ in 0..8 {
        v = submit(&f, &sub, read(&v)).unwrap();
    }
    assert_eq!(v["graph"]["links"][10], json!([12]));
    assert_eq!(v["graph"]["impacts"][0], json!([1]));
    assert_eq!(v["graph"]["impacts"][7], json!([1, 2, 3, 4]));
    assert_eq!(v["graph"]["pending"], json!([]));
    assert_eq!(
        submit(&f, &sub, dismiss(&v)).unwrap()["status"],
        "dismissed"
    );
}
