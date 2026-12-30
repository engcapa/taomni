//! Only the hosted Linux lane may open the isolated clangd and UDS fixtures.
//! Every additional owner action below is a read of that existing result.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

fn require_host() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(sessions::workspace::header_available());
}

async fn actual(f: &Fixture, sub: &str, recipe: Recipe, n: usize) -> (String, Value) {
    let (id, review) = if n == 1 {
        let result = launch(f, sub, recipe).await;
        ready(f, &result.0).await;
        result
    } else {
        let result = super::super::hosted::run(f, sub, recipe, n).await;
        super::super::hosted::available(f, &result.0).await;
        result
    };
    let cmd = json!({"type":"locations","operationId":id});
    let body = if n == 1 {
        request(sub, cmd)
    } else {
        set(sub, cmd)
    };
    let report = f.command(body).unwrap()["result"].take();
    assert_eq!(report["sha256"], review["target"]["sha256"]);
    assert_eq!(report["operationId"], id);
    (id, report)
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux. Real clangd 18 resolution, bwrap namespace, matched CLI and UDS"]
async fn orchestration_native_clangd_navigate_one_verified_line_locally_and_keep_worker_ranges_only()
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
        let (id, report) = actual(&f, &sub, recipe, n).await;
        let use_line = "int main() { return total() + total(); }";
        let mut places = vec![
            (choice(&report, "origin", 0, 0), use_line),
            (
                choice(&report, "definition", n, 0),
                "inline int total() { return 7; }",
            ),
        ];
        if n > 1 {
            assert_eq!(report["references"]["source"].as_array().unwrap().len(), 2);
            places.push((choice(&report, "reference", 0, 2), use_line));
        }
        for (selected, line) in places {
            let visible = show(&f, &sub, &id, selected, line);
            let dismissed = f.command(tick(&sub, &id, &visible, "dismiss")).unwrap();
            assert_eq!(dismissed["status"], "dismissed");
            assert!(dismissed.get("text").is_none());
            assert_eq!(history(&f)[0]["state"], "ready");
        }
        let open = show(&f, &sub, &id, choice(&report, "origin", 0, 0), use_line);
        let (code, wire, stderr) = invoke_cli(
            &cli,
            Some(f._temp.path()),
            &[claim, "--operation-id", &id],
            Some(&f.lease.token),
        );
        assert_eq!(code, 0);
        assert_eq!(wire["result"], report);
        for hidden in [
            "math.hpp",
            "example.cpp",
            "bridge.hpp",
            "return 7",
            "return total",
            "lineSha256",
            "ticket",
            "/review/",
        ] {
            assert!(!stderr.contains(hidden) && !wire.to_string().contains(hidden));
        }
        assert!(f.command(tick(&sub, &id, &open, "current")).is_err());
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
#[ignore = "Hosted Linux. An active receipt, original reviewer and complete source tree are mandatory"]
async fn orchestration_native_clangd_navigate_rejects_member_replacement_lock_and_stale_subscriptions()
 {
    require_host();
    for mode in [
        "source",
        "middle",
        "header",
        "withdraw",
        "subscription",
        "vault",
        "lease",
    ] {
        let recipe = Recipe::CppReferences;
        let (f, sub) = project(recipe, 3);
        let (id, report) = actual(&f, &sub, recipe, 3).await;
        let selected = choice(&report, "definition", 3, 0);
        let other = f.owner.subscribe("main").unwrap().subscription_id;
        assert!(f.command(context(&other, &id, &selected)).is_err());
        let grant = f.command(context(&sub, &id, &selected)).unwrap();
        let visible = if matches!(mode, "source" | "withdraw" | "subscription" | "lease") {
            Some(f.command(view(&sub, &id, &grant)).unwrap())
        } else {
            None
        };
        match mode {
            "source" => change(&f.tree.join(FILE), MAIN),
            "middle" => {
                let path = f.tree.join(BRIDGE);
                let original = fs::read_to_string(&path).unwrap();
                change(&path, &original);
            }
            "header" => change(&f.tree.join(SECOND), HEADER),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "subscription" => assert!(f.owner.unsubscribe(&sub)),
            "lease" => {
                assert_eq!(
                    f.owner
                        .leases
                        .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
                    1
                );
            }
            _ => {
                f.command(json!({"type":"cancel","operationId":id}))
                    .unwrap();
            }
        }
        if let Some(visible) = visible {
            assert!(f.command(tick(&sub, &id, &visible, "current")).is_err());
        }
        assert!(f.command(view(&sub, &id, &grant)).is_err());
        assert!(f.command(context(&sub, &id, &selected)).is_err());
        assert_eq!(fs::read_to_string(f.tree.join(FILE)).unwrap(), MAIN);
        assert_eq!(fs::read_to_string(f.tree.join(SECOND)).unwrap(), HEADER);
    }
}
