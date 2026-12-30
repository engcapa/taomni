//! Hosted Linux only. Exercise the real language session from the discovered
//! owner handoff and claim the unchanged position contract through the CLI.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

fn require_host() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(sessions::workspace::header_available());
}

async fn command(f: &Fixture, request: Value) -> Value {
    sessions::execute_workspace(f.owner.clone(), "main", f.request(request))
        .await
        .unwrap()
}

async fn discover(f: &Fixture, sub: &str, recipe: Recipe, n: usize) -> Value {
    let mut current = command(f, begin(sub, recipe, n)).await;
    for number in 1..=n {
        assert_eq!(current["target"]["discovery"]["next"]["ordinal"], number);
        let previous = current["review"].clone();
        current = command(f, step(sub, &current)).await;
        assert_ne!(current["review"], previous);
        assert_eq!(history(f), json!([]));
    }
    assert!(current["target"]["discovery"]["next"].is_null());
    current
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only. Real clangd 18 in bwrap, matching UDS and companion CLI"]
async fn orchestration_native_clangd_discovered_members_need_a_second_approval_before_the_exact_worker_claim()
 {
    require_host();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (recipe, n, claim) in [
        (Recipe::CppDefinition, 1, "definition-with-header-result"),
        (Recipe::CppReferences, 2, "references-with-headers-result"),
        (Recipe::CppReferences, 8, "references-with-headers-result"),
    ] {
        let (f, sub) = if n == 1 {
            fixture(recipe)
        } else {
            project(recipe, n)
        };
        let socket = Listener::start(&f.owner).unwrap();
        let index = discover(&f, &sub, recipe, n).await;
        let preview = command(&f, finish(&sub, &index)).await;
        assert!(f.command(finish(&sub, &index)).is_err());
        assert_eq!(history(&f), json!([]));
        let request_start = if n == 1 {
            request(&sub, start(&preview))
        } else {
            set(&sub, confirm(&preview))
        };
        let started = command(&f, request_start.clone()).await;
        assert!(f.command(request_start).is_err());
        let id = started["operationId"].as_str().unwrap();
        if n == 1 {
            ready(&f, id).await;
        } else {
            super::super::hosted::available(&f, id).await;
        }
        let location = json!({"type":"locations","operationId":id});
        let answer = command(
            &f,
            if n == 1 {
                request(&sub, location)
            } else {
                set(&sub, location)
            },
        )
        .await;
        let result = &answer["result"];
        assert_eq!(result["sha256"], index["target"]["sha256"]);
        let files = &index["target"]["discovery"]["reviewed"];
        if n == 1 {
            assert_eq!(result["headerSha256"], files[0]["sha256"]);
            assert_eq!(
                result["headerDefinition"]["start"],
                json!({"line":1,"character":11})
            );
        } else {
            assert_eq!(result["headerDefinition"]["ordinal"], n);
            assert_eq!(result["references"]["source"].as_array().unwrap().len(), 2);
            for i in 0..n {
                assert_eq!(result["headerDigests"][i], files[i]["sha256"]);
            }
        }
        assert!(
            !f.invoke(
                json!({"action":recipe.scope().action(),"operationId":id,"view":"headerDiscovery"})
            )
            .ok
        );
        let (exit, wire, stderr) = invoke_cli(
            &cli,
            Some(f._temp.path()),
            &[claim, "--operation-id", id],
            Some(&f.lease.token),
        );
        assert_eq!(exit, 0);
        assert_eq!(wire["result"], *result);
        assert!(
            !f.invoke(
                json!({"action":recipe.scope().action(),"operationId":id,"view":result["view"]})
            )
            .ok
        );
        for hidden in [
            "bridge.hpp",
            "math.hpp",
            "return total",
            "return 7",
            "/review/",
            "example.cpp",
            "indexDigest",
            "unselected.h",
        ] {
            assert!(!wire.to_string().contains(hidden) && !stderr.contains(hidden));
            assert!(!history(&f).to_string().contains(hidden));
        }
        assert_eq!(history(&f)[0]["state"], "consumed");
        assert_eq!(
            fs::read_to_string(f.tree.join(FILE)).unwrap(),
            if n == 1 { SOURCE } else { MAIN }
        );
        assert_eq!(fs::read_to_string(f.tree.join(SECOND)).unwrap(), HEADER);
        socket.stop();
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only. Real file, subscription and lease replacement before supervised launch"]
async fn orchestration_native_clangd_discovery_stops_on_permission_or_file_changes_before_execution()
 {
    use std::os::unix::fs::{PermissionsExt, symlink};
    require_host();
    for mode in [
        "link",
        "permissions",
        "replace",
        "lease",
        "subscription",
        "locked",
        "discard",
        "after",
    ] {
        let recipe = Recipe::CppReferences;
        let (f, sub) = project(recipe, 2);
        let row = discover(&f, &sub, recipe, 2).await;
        let approve = finish(&sub, &row);
        let header = f.tree.join(SECOND);
        let start = match mode {
            "link" => {
                fs::rename(&header, f.tree.join("private-copy.h")).unwrap();
                symlink(f.tree.join("private-copy.h"), &header).unwrap();
                approve
            }
            "permissions" => {
                fs::set_permissions(&header, fs::Permissions::from_mode(0o620)).unwrap();
                approve
            }
            "replace" => {
                change(&header, HEADER);
                approve
            }
            "lease" => {
                assert_eq!(
                    f.owner
                        .leases
                        .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
                    1
                );
                approve
            }
            "subscription" => {
                assert!(f.owner.unsubscribe(&sub));
                approve
            }
            "locked" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                approve
            }
            "discard" => {
                assert_eq!(
                    command(&f, discard(&sub, &row)).await["status"],
                    "discarded"
                );
                approve
            }
            "after" => {
                let valid = command(&f, approve).await;
                change(&header, HEADER);
                set(&sub, confirm(&valid))
            }
            _ => unreachable!(),
        };
        assert!(
            sessions::execute_workspace(f.owner.clone(), "main", f.request(start))
                .await
                .is_err(),
            "{mode}"
        );
        assert!(
            f.owner
                .worker_sessions
                .find(f.lease.dispatch_id.as_deref().unwrap())
                .unwrap()
                .is_none()
        );
        let count: i64 = f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .query_row("SELECT count(*) FROM workspace_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        assert_eq!(fs::read_to_string(f.tree.join(FILE)).unwrap(), MAIN);
    }
}
