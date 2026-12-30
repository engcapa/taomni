use super::*;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
};
use tokio::time::{Duration, sleep, timeout};

const SOURCE: &str = "#include \"math.hpp\"\nint main() { return total() + total(); }\n";
const HEADER: &str = "#pragma once\ninline int total() { return 7; }\n";
const FILE: &str = "src/example.cpp";
const SECOND: &str = "src/math.hpp";

fn write(path: &std::path::Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn inspect(recipe: Recipe) -> Value {
    json!({"type":"inspect","recipe":recipe,"relativePath":FILE,"headerName":"math.hpp",
        "query":{"position":{"line":1,"character":20},"identifier":"total","dryRun":false}})
}
fn request(sub: &str, command: Value) -> Value {
    json!({"type":"publicHeader","pair":{"subscriptionId":sub,"command":command}})
}
fn start(review: &Value) -> Value {
    json!({"type":"start","review":review["review"],"manifestDigest":review["target"]["header"]["manifestDigest"],
        "confirmed":true,"publicSources":true})
}
fn history(f: &Fixture) -> Value {
    f.command(json!({"type":"history"})).unwrap()["items"].clone()
}

fn fixture(recipe: Recipe) -> (Fixture, String) {
    assert!(recipe.available());
    let f = Fixture::new(recipe.scope());
    let sub = f.owner.subscribe("main").unwrap().subscription_id;
    let src = f.tree.join("src");
    fs::DirBuilder::new().mode(0o700).create(&src).unwrap();
    write(&f.tree.join(FILE), SOURCE);
    write(&f.tree.join(SECOND), HEADER);
    write(&src.join("unselected.h"), "#error do_not_open\n");
    write(
        &f.tree.join(".clangd"),
        "CompileFlags:\n  Add: [-include, unselected.h]\n",
    );
    write(
        &src.join("compile_commands.json"),
        "untrusted and not part of the translation unit",
    );
    (f, sub)
}
fn change(path: &std::path::Path, original: &str) {
    fs::rename(path, path.with_extension("previous")).unwrap();
    write(path, original);
}

#[test]
fn r776_header_ipc_shapes_are_disjoint_from_legacy_project_rename_start_and_command_input() {
    let command = inspect(Recipe::CppDefinition);
    let envelope = |cmd: &Value| {
        serde_json::from_value::<sessions::Request>(json!({
            "generation":"g","taskId":"task","dispatchId":"d","command":cmd
        }))
    };
    assert!(envelope(&request("s", command.clone())).is_ok());
    assert!(envelope(&command).is_err());
    for extra in [
        "projectFiles",
        "cwd",
        "paths",
        "args",
        "config",
        "flags",
        "tool",
        "action",
        "host",
        "script",
    ] {
        let mut other = command.clone();
        other[extra] = json!("unsupported");
        assert!(envelope(&request("s", other)).is_err());
    }
    assert!(
        envelope(&json!({"type":"start","review":"r","confirmed":true,
        "manifestDigest":"d","publicSources":true}))
        .is_err()
    );
    let value = json!({"type":"start","review":"r","manifestDigest":"d","publicSources":true,"confirmed":true});
    assert!(envelope(&request("s", value.clone())).is_ok());
    for key in ["manifestDigest", "publicSources", "confirmed", "review"] {
        let mut wrong = value.clone();
        wrong.as_object_mut().unwrap().remove(key);
        assert!(envelope(&request("s", wrong)).is_err());
    }
    assert!(!Recipe::CppDefinition.project());
    assert!(!Recipe::CppReferences.project());
}

#[tokio::test]
async fn r776_header_availability_inherits_the_original_linux_gate_and_refuses_wrong_targets() {
    for recipe in [Recipe::CppDefinition, Recipe::CppReferences] {
        assert_eq!(super::super::header_available(), recipe.available());
        assert!(
            sessions::single_plan(
                "Codex",
                &[
                    recipe.scope().action().into(),
                    "workspace.build_project".into()
                ]
            )
            .is_err()
        );
        if !recipe.available() {
            assert!(sessions::workspace::recipes(recipe.scope()).is_empty());
            assert!(recipe.require(recipe.scope(), FILE).is_err());
            continue;
        }
        let (f, sub) = fixture(recipe);
        let body = || request(&sub, inspect(recipe));
        assert!(
            sessions::execute_workspace(f.owner.clone(), "other", f.request(body()))
                .await
                .is_err()
        );
        assert!(f.command(request("other", inspect(recipe))).is_err());
        assert!(
            f.command(request(&sub, inspect(Recipe::CppRenamePreview)))
                .is_err()
        );
        let mut old = inspect(recipe);
        old.as_object_mut().unwrap().remove("headerName");
        old["projectFiles"] = json!(["math.hpp"]);
        assert!(f.command(old).is_err());
        let first = f.command(body()).unwrap();
        let mut forged = start(&first);
        forged["manifestDigest"] = json!("0".repeat(64));
        assert!(f.command(request(&sub, forged)).is_err());
        assert!(f.command(request(&sub, start(&first))).is_err());
        for mode in ["legacy", "decline", "subscriber", "source", "header"] {
            let current = f.command(body()).unwrap();
            let mut choice = start(&current);
            match mode {
                "legacy" => {
                    assert!(
                        f.command(
                            json!({"type":"start","review":current["review"],"confirmed":true})
                        )
                        .is_err()
                    );
                }
                "decline" => choice["publicSources"] = json!(false),
                "subscriber" => {
                    let other = f.owner.subscribe("main").unwrap().subscription_id;
                    assert!(f.command(request(&other, choice.clone())).is_err());
                }
                "source" => change(&f.tree.join(FILE), SOURCE),
                "header" => change(&f.tree.join(SECOND), HEADER),
                _ => unreachable!(),
            }
            assert!(f.command(request(&sub, choice)).is_err());
            assert_eq!(history(&f), json!([]));
        }
    }
}

async fn launch(f: &Fixture, sub: &str, recipe: Recipe) -> (String, Value) {
    let review = sessions::execute_workspace(
        f.owner.clone(),
        "main",
        f.request(request(sub, inspect(recipe))),
    )
    .await
    .unwrap();
    assert_eq!(review["target"]["header"]["relativePath"], SECOND);
    assert_eq!(review["target"]["header"]["input"], "/review/math.hpp");
    assert_eq!(review["target"]["relativePath"], FILE);
    for source in [
        "return 7",
        "int main",
        "unselected.h",
        "compile_commands.json",
    ] {
        assert!(!review.to_string().contains(source));
    }
    let begin = request(sub, start(&review));
    let receipt = sessions::execute_workspace(f.owner.clone(), "main", f.request(begin.clone()))
        .await
        .unwrap();
    assert_eq!(
        receipt["manifestDigest"],
        review["target"]["header"]["manifestDigest"]
    );
    assert!(f.command(begin).is_err());
    (receipt["operationId"].as_str().unwrap().to_owned(), review)
}

async fn ready(f: &Fixture, id: &str) {
    timeout(Duration::from_secs(40), async {
        loop {
            let rows = history(f);
            let row = &rows[0];
            assert_eq!(row["operationId"], id);
            assert_eq!(row["view"], "publicHeader");
            for sensitive in ["math.hpp", "example.cpp", "/review", "total", "sha256"] {
                assert!(!rows.to_string().contains(sensitive));
            }
            if row["state"] == "ready" {
                assert_eq!(row["exitCode"], 0);
                return;
            }
            assert_eq!(row["state"], "reading", "{row}");
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap()
}

fn verify(value: &Value, review: &Value, recipe: Recipe) {
    assert_eq!(value["query"], review["target"]["query"]);
    assert_eq!(value["sha256"], review["target"]["sha256"]);
    assert_eq!(value["headerSha256"], review["target"]["header"]["sha256"]);
    assert_eq!(
        value["headerDefinition"],
        json!({"start":{"line":1,"character":11},"end":{"line":1,"character":16}})
    );
    assert_eq!(value["view"], "publicHeader");
    assert_eq!(value["exitCode"], 0);
    for name in [
        "math.hpp",
        "example.cpp",
        "file:///",
        "/review",
        "unselected",
        "return 7",
        "int main",
        "argv",
        "command",
    ] {
        assert!(!value.to_string().contains(name));
    }
    if recipe == Recipe::CppReferences {
        let refs = &value["references"];
        assert_eq!(
            refs["source"],
            json!([
                {"start":{"line":1,"character":20},"end":{"line":1,"character":25}},
                {"start":{"line":1,"character":30},"end":{"line":1,"character":35}},
            ])
        );
        // A TU-only server may omit a declaration from references. It
        // must nevertheless have resolved the exact definition above.
        let header = refs["header"].as_array().unwrap();
        assert!(header.is_empty() || refs["header"] == json!([value["headerDefinition"]]));
    } else {
        assert!(value.get("references").is_none());
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with the production clangd 18, paired CLI, isolated UDS and real bwrap"]
async fn orchestration_native_clangd_public_header_requires_real_cross_file_resolution_and_one_claim()
 {
    use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (recipe, old, cmd) in [
        (
            Recipe::CppDefinition,
            "definition-result",
            "definition-with-header-result",
        ),
        (
            Recipe::CppReferences,
            "references-result",
            "references-with-header-result",
        ),
    ] {
        let (f, sub) = fixture(recipe);
        let listener = Listener::start(&f.owner).unwrap();
        let (id, review) = launch(&f, &sub, recipe).await;
        ready(&f, &id).await;
        let check = request(&sub, json!({"type":"locations","operationId":id}));
        let preview = f.command(check.clone()).unwrap();
        verify(&preview["result"], &review, recipe);
        assert_eq!(history(&f)[0]["state"], "ready");
        let run =
            |args: &[&str]| invoke_cli(&cli, Some(f._temp.path()), args, Some(&f.lease.token));
        let (code, list, _) = run(&["session-list"]);
        assert_eq!(code, 0);
        assert_eq!(list["result"]["items"][0]["view"], "publicHeader");
        let (code, get, _) = run(&["session-get", "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(get["result"], list["result"]["items"][0]);
        assert_ne!(run(&[old, "--operation-id", &id]).0, 0);
        assert_ne!(run(&["rename-preview", "--operation-id", &id]).0, 0);
        let (code, body, stderr) = run(&[cmd, "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(body["result"], preview["result"]);
        assert!(!stderr.contains("total") && !stderr.contains("math.hpp"));
        assert_ne!(run(&[cmd, "--operation-id", &id]).0, 0);
        assert_eq!(history(&f)[0]["state"], "consumed");
        assert!(f.command(check).is_err());
        assert_eq!(fs::read_to_string(f.tree.join(FILE)).unwrap(), SOURCE);
        assert_eq!(fs::read_to_string(f.tree.join(SECOND)).unwrap(), HEADER);
        listener.stop();
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only. Real clangd completion, held results and independent revocation"]
async fn orchestration_native_clangd_public_header_withdrawal_source_swap_and_lock_never_publish_old_ranges()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for mode in [
        "withdraw", "source", "header", "role", "vault", "pending", "lease",
    ] {
        let recipe = Recipe::CppDefinition;
        let (f, sub) = fixture(recipe);
        let (id, _) = launch(&f, &sub, recipe).await;
        if mode != "pending" {
            ready(&f, &id).await;
        }
        let check = request(&sub, json!({"type":"locations","operationId":id}));
        match mode {
            "withdraw" | "pending" => {
                let reply = f
                    .command(json!({"type":"cancel","operationId":id}))
                    .unwrap();
                assert!(matches!(
                    reply["status"].as_str(),
                    Some("revoked" | "cancelling")
                ));
            }
            "source" => change(&f.tree.join(FILE), SOURCE),
            "header" => change(&f.tree.join(SECOND), HEADER),
            "lease" => {
                use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
                let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
                let socket = Listener::start(&f.owner).unwrap();
                let old = &f.lease;
                let replacement = f
                    .owner
                    .leases
                    .issue(
                        old.principal.clone(),
                        old.role,
                        "g",
                        f.owner.instance_id(),
                        old.run_id.clone(),
                        old.dispatch_id.clone(),
                        old.epoch,
                        "cli",
                        now_ms(),
                    )
                    .unwrap();
                for token in [&old.token, &replacement.token] {
                    let (code, _, stderr) = invoke_cli(
                        &cli,
                        Some(f._temp.path()),
                        &["definition-with-header-result", "--operation-id", &id],
                        Some(token),
                    );
                    assert_ne!(code, 0);
                    assert!(!stderr.contains("math.hpp") && !stderr.contains("total"));
                }
                socket.stop();
            }
            "role" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
                        [&id],
                    )
                    .unwrap();
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(f.command(check).is_err());
        assert!(
            !f.invoke(json!({"action":"lsp.definition","operationId":id,"view":"publicHeader"}))
                .ok
        );
        if mode != "vault" {
            timeout(Duration::from_secs(40), async {
                loop {
                    let row = history(&f);
                    if !matches!(
                        row[0]["state"].as_str(),
                        Some("cancelling" | "reading" | "ready")
                    ) {
                        assert_ne!(row[0]["state"], "consumed");
                        break;
                    }
                    sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
        }
    }
}

#[path = "header_receipt_tests.rs"]
mod receipt;

#[path = "header_set_flows.rs"]
mod tree;
