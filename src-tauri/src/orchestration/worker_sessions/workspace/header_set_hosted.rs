//! Hosted Linux only. Use the original managed CLI, isolation, bwrap,
//! clangd 18, linked fixture, receipts and real scoped UDS. Never spawn
//! a process or perform native permission checks in ordinary tests.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

pub(super) async fn run(f: &Fixture, sub: &str, recipe: Recipe, n: usize) -> (String, Value) {
    let review = sessions::execute_workspace(
        f.owner.clone(),
        "main",
        f.request(set(sub, inspect_set(recipe, n))),
    )
    .await
    .unwrap();
    let members = review["target"]["headerSet"]["members"].as_array().unwrap();
    assert_eq!(members.len(), n);
    for (i, row) in members.iter().enumerate() {
        assert_eq!(row["ordinal"], i + 1);
        assert_eq!(row["parent"], i);
        assert_eq!(row["input"], format!("/review/{}", files(n)[i]));
    }
    for private in [
        "return total",
        "return 7",
        "int main",
        "unselected.h",
        "compile_commands.json",
    ] {
        assert!(!review.to_string().contains(private));
    }
    let command = set(sub, confirm(&review));
    let receipt = sessions::execute_workspace(f.owner.clone(), "main", f.request(command.clone()))
        .await
        .unwrap();
    assert_eq!(
        receipt["manifestDigest"],
        review["target"]["headerSet"]["manifestDigest"]
    );
    assert_eq!(receipt["view"], "publicHeaders");
    assert!(f.command(command).is_err());
    (receipt["operationId"].as_str().unwrap().to_owned(), review)
}

pub(super) async fn available(f: &Fixture, id: &str) {
    timeout(Duration::from_secs(40), async {
        loop {
            let rows = history(f);
            let row = &rows[0];
            assert_eq!(row["operationId"], id);
            assert_eq!(row["view"], "publicHeaders");
            for secret in [
                "bridge.hpp",
                "math.hpp",
                "source.cpp",
                "total",
                "sha256",
                "headerDigests",
                "manifestDigest",
                "/review/",
            ] {
                assert!(!rows.to_string().contains(secret));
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
    .unwrap();
}

fn verify_locations(result: &Value, approval: &Value, n: usize, recipe: Recipe) {
    let members = approval["target"]["headerSet"]["members"]
        .as_array()
        .unwrap();
    assert_eq!(
        result["headerDigests"],
        json!(members.iter().map(|m| &m["sha256"]).collect::<Vec<_>>())
    );
    assert_eq!(result["sha256"], approval["target"]["sha256"]);
    assert_eq!(result["query"], approval["target"]["query"]);
    let location = |line: usize, col: usize| json!({"start":{"line":line,"character":col},"end":{"line":line,"character":col+5}});
    assert_eq!(
        result["headerDefinition"],
        json!({"ordinal":n,"range":location(1,11)})
    );
    assert_eq!(result["view"], "publicHeaders");
    assert_eq!(result["exitCode"], 0);
    for private in [
        "bridge.hpp",
        "math.hpp",
        "file:///",
        "/review",
        "step0",
        "compile_commands",
        "return 7",
        "command",
        "argv",
        "int main",
    ] {
        assert!(!result.to_string().contains(private));
    }
    if recipe == Recipe::CppReferences {
        assert_eq!(
            result["references"]["source"],
            json!([location(1, 20), location(1, 30)])
        );
        let groups = result["references"]["headers"].as_array().unwrap();
        assert_eq!(groups.len(), n);
        for (i, group) in groups.iter().enumerate() {
            // A translation-unit-only server may omit references from
            // headers. Never invent a reference from the definition.
            let expected = if i + 1 == n {
                location(1, 11)
            } else {
                let row = format!("inline int step{i}() {{ return total(); }}");
                location(2, row.find("total").unwrap())
            };
            assert!(group.as_array().unwrap().is_empty() || *group == json!([expected]));
        }
    } else {
        assert!(result.get("references").is_none());
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with matching CLI, protected lease, clangd 18, namespaces and bwrap"]
async fn orchestration_native_clangd_header_tree_requires_one_real_definition_and_exact_grouped_worker_claim()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (recipe, n, legacy, pair, cmd) in [
        (
            Recipe::CppDefinition,
            2,
            "definition-result",
            "definition-with-header-result",
            "definition-with-headers-result",
        ),
        (
            Recipe::CppReferences,
            8,
            "references-result",
            "references-with-header-result",
            "references-with-headers-result",
        ),
    ] {
        let (f, sub) = project(recipe, n);
        let original = files(n)
            .into_iter()
            .map(|name| {
                let path = f.tree.join("src").join(name);
                let before = fs::read(&path).unwrap();
                (path, before)
            })
            .collect::<Vec<_>>();
        let socket = Listener::start(&f.owner).unwrap();
        let (id, review) = run(&f, &sub, recipe, n).await;
        available(&f, &id).await;
        let command = json!({"type":"locations","operationId":id});
        assert!(f.command(request(&sub, command.clone())).is_err());
        let other = f.owner.subscribe("main").unwrap().subscription_id;
        assert!(f.command(set(&other, command.clone())).is_err());
        let location = f.command(set(&sub, command.clone())).unwrap();
        verify_locations(&location["result"], &review, n, recipe);
        assert_eq!(history(&f)[0]["state"], "ready");
        let call =
            |args: &[&str]| invoke_cli(&cli, Some(f._temp.path()), args, Some(&f.lease.token));
        let (code, list, _) = call(&["session-list"]);
        assert_eq!(code, 0);
        assert_eq!(list["result"]["items"][0]["view"], "publicHeaders");
        let (code, get, _) = call(&["session-get", "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(get["result"], list["result"]["items"][0]);
        for denied in [legacy, pair, "rename-preview"] {
            assert_ne!(call(&[denied, "--operation-id", &id]).0, 0);
        }
        let (code, result, stderr) = call(&[cmd, "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(result["result"], location["result"]);
        assert!(!stderr.contains("total") && !stderr.contains("bridge.hpp"));
        assert_ne!(call(&[cmd, "--operation-id", &id]).0, 0);
        assert!(f.command(set(&sub, command)).is_err());
        assert_eq!(history(&f)[0]["state"], "consumed");
        assert_eq!(fs::read_to_string(f.tree.join(FILE)).unwrap(), MAIN);
        for (path, data) in original {
            assert_eq!(fs::read(path).unwrap(), data);
        }
        assert_eq!(
            fs::read_to_string(f.tree.join("src/unselected.h")).unwrap(),
            "#error do_not_open\n"
        );
        socket.stop();
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with matching CLI, real bwrap and clangd 18"]
async fn orchestration_native_clangd_header_tree_rejects_stale_members_approvals_subscriptions_and_lease_rotations()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    for reason in [
        "cancel",
        "pending",
        "middle",
        "last",
        "subscription",
        "vault",
        "lease",
        "policy",
    ] {
        let recipe = Recipe::CppDefinition;
        let (f, sub) = project(recipe, 4);
        let (id, _) = run(&f, &sub, recipe, 4).await;
        if reason != "pending" {
            available(&f, &id).await;
        }
        let command = set(&sub, json!({"type":"locations","operationId":id}));
        match reason {
            "pending" | "cancel" => {
                let result = f
                    .command(json!({"type":"cancel","operationId":id}))
                    .unwrap();
                assert!(matches!(
                    result["status"].as_str(),
                    Some("revoked" | "cancelling")
                ));
            }
            "middle" => {
                let selected = f.tree.join("src/node1.hpp");
                change(&selected, &fs::read_to_string(&selected).unwrap());
            }
            "last" => change(&f.tree.join(SECOND), HEADER),
            "subscription" => assert!(f.owner.unsubscribe(&sub)),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "lease" => {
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
                        &["definition-with-headers-result", "--operation-id", &id],
                        Some(token),
                    );
                    assert_ne!(code, 0);
                    assert!(!stderr.contains("math.hpp") && !stderr.contains("total"));
                }
                socket.stop();
            }
            _ => {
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
        }
        assert!(f.command(command).is_err(), "{reason}");
        assert!(
            !f.invoke(json!({"action":"lsp.definition","operationId":id,"view":"publicHeaders"}))
                .ok
        );
        if reason != "vault" {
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
