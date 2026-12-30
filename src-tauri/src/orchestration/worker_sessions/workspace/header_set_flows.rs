//! Real desktop requests over synthetic private checkout and Agent SQLite
//! fixtures. The ordinary tests stop at validation or ledger creation.
//! Only ignored hosted tests can launch a language process.
use super::*;

const MAIN: &str = "#include \"bridge.hpp\"\nint main() { return total() + total(); }\n";
const BRIDGE: &str = "src/bridge.hpp";

fn files(count: usize) -> Vec<String> {
    let mut v = vec!["bridge.hpp".into()];
    for n in 1..count - 1 {
        v.push(format!("node{n}.hpp"));
    }
    v.push("math.hpp".into());
    v
}

fn project(recipe: Recipe, count: usize) -> (Fixture, String) {
    let (f, owner) = fixture(recipe);
    fs::write(f.tree.join(FILE), MAIN).unwrap();
    for (i, row) in files(count).windows(2).enumerate() {
        let body = format!(
            "#pragma once\n#include \"{}\"\ninline int step{i}() {{ return total(); }}\n",
            row[1]
        );
        write(&f.tree.join("src").join(&row[0]), &body);
    }
    (f, owner)
}

fn set(sub: &str, command: Value) -> Value {
    json!({"type":"publicHeaders","set":{"subscriptionId":sub,"command":command}})
}
fn inspect_set(recipe: Recipe, n: usize) -> Value {
    json!({"type":"inspect","recipe":recipe,"relativePath":FILE,"headerNames":files(n),
        "query":{"position":{"line":1,"character":20},"identifier":"total","dryRun":false}})
}
fn confirm(preview: &Value) -> Value {
    let set = &preview["target"]["headerSet"];
    let approved = set["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            json!({
                "ordinal":m["ordinal"],"parent":m["parent"],"bytes":m["bytes"],"sha256":m["sha256"]
            })
        })
        .collect::<Vec<_>>();
    json!({"type":"start","review":preview["review"],"manifestDigest":set["manifestDigest"],
        "reviewedHeaders":approved,"confirmed":true,"publicSources":true})
}

#[test]
fn r856_header_group_commands_are_closed_to_unlisted_sources_paths_flags_legacy_fields_and_replacement()
 {
    let cmd = inspect_set(Recipe::CppDefinition, 2);
    let parse = |command: Value| {
        serde_json::from_value::<sessions::Request>(
            json!({"generation":"g","taskId":"task","dispatchId":"d","command":command}),
        )
    };
    assert!(parse(set("sub", cmd.clone())).is_ok());
    assert!(parse(request("sub", cmd.clone())).is_err());
    assert!(parse(set("sub", inspect(Recipe::CppDefinition))).is_err());
    for extra in [
        "tool",
        "headerName",
        "headerPath",
        "files",
        "projectFiles",
        "arguments",
        "cwd",
        "links",
        "target",
        "url",
        "replacement",
        "output",
        "command",
        "index",
    ] {
        let mut changed = cmd.clone();
        changed[extra] = json!("foreign");
        assert!(parse(set("sub", changed)).is_err(), "{extra}");
    }
    let approved = json!({"type":"start","review":"id","manifestDigest":"s","confirmed":true,
        "publicSources":true,"reviewedHeaders":[{"ordinal":1,"parent":0,"bytes":1,"sha256":"a"},
        {"ordinal":2,"parent":1,"bytes":2,"sha256":"b"}]});
    assert!(parse(set("sub", approved.clone())).is_ok());
    assert!(parse(request("sub", approved.clone())).is_err());
    for extra in ["path", "name", "text", "uri", "source", "verified"] {
        let mut altered = approved.clone();
        altered["reviewedHeaders"][0][extra] = json!("file");
        assert!(parse(set("sub", altered)).is_err(), "{extra}");
    }
}

#[tokio::test]
async fn r856_header_group_requires_original_owner_authorized_worktree_action_and_each_reviewed_member()
 {
    for recipe in [Recipe::CppDefinition, Recipe::CppReferences] {
        if !recipe.available() {
            assert!(recipe.require(recipe.scope(), FILE).is_err());
            continue;
        }
        let (f, sub) = project(recipe, 3);
        let inspect = || set(&sub, inspect_set(recipe, 3));
        assert!(
            sessions::execute_workspace(f.owner.clone(), "other", f.request(inspect()))
                .await
                .is_err()
        );
        assert!(f.command(set("wrong", inspect_set(recipe, 3))).is_err());
        assert!(
            f.command(set(&sub, inspect_set(Recipe::CppRenamePreview, 3)))
                .is_err()
        );
        let mut missing = inspect_set(recipe, 3);
        missing["headerNames"] = json!(["bridge.hpp", "math.hpp"]);
        assert!(f.command(set(&sub, missing)).is_err());
        let mut extra = inspect_set(recipe, 3);
        extra["headerNames"]
            .as_array_mut()
            .unwrap()
            .push(json!("unselected.h"));
        assert!(f.command(set(&sub, extra)).is_err());
        for invalid in 0..13 {
            let review = f.command(inspect()).unwrap();
            let mut cmd = confirm(&review);
            let mut target = sub.clone();
            match invalid {
                0 => cmd["reviewedHeaders"][1]["parent"] = json!(0),
                1 => cmd["reviewedHeaders"][0]["ordinal"] = json!(2),
                2 => cmd["reviewedHeaders"][2]["bytes"] = json!(0),
                3 => cmd["reviewedHeaders"][0]["sha256"] = json!("b".repeat(64)),
                4 => cmd["reviewedHeaders"].as_array_mut().unwrap().swap(1, 2),
                5 => cmd["reviewedHeaders"].as_array_mut().unwrap().truncate(2),
                6 => cmd["reviewedHeaders"][1] = cmd["reviewedHeaders"][0].clone(),
                7 => cmd["manifestDigest"] = json!("a".repeat(64)),
                8 => cmd["confirmed"] = json!(false),
                9 => cmd["publicSources"] = json!(false),
                10 => target = f.owner.subscribe("main").unwrap().subscription_id,
                11 => {
                    let old = json!({"type":"start","review":review["review"],
                        "manifestDigest":cmd["manifestDigest"],"confirmed":true,"publicSources":true});
                    assert!(f.command(request(&sub, old)).is_err());
                }
                _ => assert!(
                    f.command(json!({"type":"start","review":review["review"],"confirmed":true}))
                        .is_err()
                ),
            }
            assert!(f.command(set(&target, cmd)).is_err(), "{invalid}");
            assert!(f.command(set(&sub, confirm(&review))).is_err());
            assert_eq!(history(&f), json!([]));
        }
    }
}

#[tokio::test]
async fn r856_equal_byte_replacement_of_any_selected_member_or_a_new_head_revokes_the_entire_plan()
{
    let recipe = Recipe::CppReferences;
    if !recipe.available() {
        assert!(recipe.require(recipe.scope(), FILE).is_err());
        return;
    }
    for file in [
        FILE,
        BRIDGE,
        "src/node1.hpp",
        SECOND,
        "head",
        "subscription",
    ] {
        let (f, sub) = project(recipe, 3);
        let review = f.command(set(&sub, inspect_set(recipe, 3))).unwrap();
        assert!(review["target"].get("header").is_none());
        let rows = review["target"]["headerSet"]["members"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (i, m) in rows.iter().enumerate() {
            assert_eq!(m["ordinal"], i + 1);
            assert_eq!(m["parent"], i);
            assert_eq!(m["input"], format!("/review/{}", files(3)[i]));
            assert_eq!(m["relativePath"], format!("src/{}", files(3)[i]));
            let data = fs::read(f.tree.join(m["relativePath"].as_str().unwrap())).unwrap();
            assert_eq!(m["bytes"], data.len());
            assert_eq!(
                m["sha256"],
                hex::encode(<sha2::Sha256 as sha2::Digest>::digest(data))
            );
        }
        for secret in [
            "return 7",
            "int main",
            "unselected.h",
            "compile_commands.json",
            "--project",
            "step0()",
        ] {
            assert!(!review.to_string().contains(secret));
        }
        match file {
            "head" => fs::write(&f.head, format!("{}\n", "c".repeat(40))).unwrap(),
            "subscription" => assert!(f.owner.unsubscribe(&sub)),
            _ => {
                let path = f.tree.join(file);
                change(&path, &fs::read_to_string(&path).unwrap());
            }
        }
        assert!(f.command(set(&sub, confirm(&review))).is_err(), "{file}");
        assert_eq!(history(&f), json!([]));
    }
}

#[tokio::test]
async fn r856_open_multi_header_receipts_retain_their_exact_action_and_are_retired_after_restart_or_revocation()
 {
    let recipe = Recipe::CppReferences;
    if !recipe.available() {
        assert!(recipe.require(recipe.scope(), FILE).is_err());
        return;
    }
    for mode in ["restart", "swap", "policy", "subscription"] {
        let (f, sub) = project(recipe, 8);
        let preview = f.command(set(&sub, inspect_set(recipe, 8))).unwrap();
        let review = f
            .owner
            .worker_sessions
            .take_for(
                f.lease.dispatch_id.as_deref().unwrap(),
                &f.task,
                preview["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
                COMMAND,
            )
            .unwrap();
        let input = review.input().ok().unwrap();
        let approved = confirm(&preview);
        let digest = approved["manifestDigest"].as_str().unwrap();
        let members = approved["reviewedHeaders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["ordinal"].as_u64().unwrap() as usize,
                    v["parent"].as_u64().unwrap() as usize,
                    v["bytes"].as_u64().unwrap(),
                    v["sha256"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        input.confirm_headers(&sub, digest, &members).unwrap();
        assert!(input.confirm_pair(&sub, digest).is_err());
        let op = sessions::Operation::new(review.clone()).unwrap();
        op.start(&f.owner).unwrap();
        assert!(input.confirm_headers(&sub, digest, &members).is_err());
        assert!(op.ensure_current().is_ok());
        let row = history(&f)[0].clone();
        assert_eq!(row["view"], "publicHeaders");
        assert_eq!(row["state"], "reading");
        assert!(row["exitCode"].is_null());
        for value in [
            "bridge.hpp",
            "total",
            "step0",
            "/review/",
            "headerDigests",
            "manifestDigest",
        ] {
            assert!(!row.to_string().contains(value));
        }
        let request = set(&sub, json!({"type":"locations","operationId":op.id}));
        assert!(f.command(request.clone()).is_err());
        for view in [None, Some("publicHeader"), Some("publicHeaders")] {
            let mut body = json!({"action":"lsp.references","operationId":op.id});
            if let Some(view) = view {
                body["view"] = json!(view);
            }
            assert!(!f.invoke(body).ok);
        }
        assert!(op.ensure_current().is_ok());
        match mode {
            "restart" => {
                let store = f.owner.store_guard().unwrap();
                let query = || {
                    store
                        .conn
                        .query_row(
                            "SELECT policy,result FROM audit_log WHERE operation_id=?1",
                            [&op.id],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                        )
                        .unwrap()
                };
                assert_eq!(
                    query(),
                    (
                        "worker.language.headers.references.v1".into(),
                        "reading".into()
                    )
                );
                sessions::recover(&store.conn, now_ms()).unwrap();
                sessions::recover(&store.conn, now_ms()).unwrap();
                assert_eq!(
                    query(),
                    (
                        "worker.language.headers.references.v1".into(),
                        "interrupted".into()
                    )
                );
            }
            "swap" => change(&f.tree.join(SECOND), HEADER),
            "policy" => {
                f.owner.store_guard().unwrap().conn.execute(
                    "UPDATE audit_log SET policy='worker.language.header.references.v1' WHERE operation_id=?1",[&op.id]
                ).unwrap();
            }
            _ => assert!(f.owner.unsubscribe(&sub)),
        }
        assert!(op.ensure_current().is_err(), "{mode}");
        assert!(f.command(request).is_err());
        f.owner.worker_sessions.release(&op);
    }
}

#[path = "header_set_hosted.rs"]
mod hosted;

#[path = "header_navigation_flows.rs"]
mod navigation;

#[path = "header_discovery_flows.rs"]
mod discovery;

#[path = "header_rename_flows.rs"]
mod rename;
