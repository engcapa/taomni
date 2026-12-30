//! Hosted only. A signed-off Linux fixture must actually compile, hit a
//! breakpoint, step and disconnect before a matching CLI can consume.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
use tokio::time::{Duration, sleep, timeout};

fn hosted() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(debug_available());
}

async fn launch(f: &Fixture, sub: &str, n: u32) -> String {
    let inspected =
        sessions::execute_workspace(f.owner.clone(), "main", f.request(sample(sub, request(n))))
            .await
            .unwrap();
    assert_eq!(inspected["target"]["stopLines"], json!(lines(n)));
    let cmd = approved(f, sub, n);
    let previous = json!({"type":"withdraw","review":inspected["review"]});
    assert!(f.command(sample(sub, previous)).is_err());
    let input = sample(sub, cmd);
    let operation = sessions::execute_workspace(f.owner.clone(), "main", f.request(input.clone()))
        .await
        .unwrap();
    assert_eq!(operation["status"], "started");
    assert_eq!(operation["stepCount"], n);
    assert_eq!(operation["view"], "debugSteps");
    assert!(f.command(input).is_err());
    operation["operationId"].as_str().unwrap().to_owned()
}

async fn ready(f: &Fixture, sub: &str, id: &str, n: u32) {
    timeout(Duration::from_secs(45), async {
        loop {
            let page = f.command(status(sub)).unwrap();
            let current = &page["current"];
            assert_eq!(current["operationId"], id);
            assert_eq!(current["view"], "debugSteps");
            assert_eq!(current["stopLines"], json!(lines(n)));
            assert_eq!(current["stepCount"], n);
            assert_eq!(page["items"][0]["state"], current["state"]);
            for hidden in [NAME, "total", "scale", "stops", "/tmp", "/review"] {
                assert!(!page["items"].to_string().contains(hidden));
            }
            if current["state"] == "ready" {
                assert_eq!(current["sample"], expected(id, n));
                break;
            }
            assert_eq!(current["state"], "reading", "{}", page["items"]);
            assert!(current.get("sample").is_none());
            sleep(Duration::from_millis(60)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux, real GDB 15 DAP, GCC, bwrap, UDS and matching CLI"]
async fn orchestration_native_debug_steps_release_every_verified_stop_once_for_the_original_cli() {
    hosted();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for n in [2, 3, 4] {
        let (f, sub) = fresh();
        let canary = f.tree.join(".gdbinit");
        fs::write(&canary, "quit 73\n").unwrap();
        fs::write(f.tree.join("launch.py"), "raise SystemExit(73)").unwrap();
        let socket = Listener::start(&f.owner).unwrap();
        let id = launch(&f, &sub, n).await;
        ready(&f, &sub, &id, n).await;
        let call = |name: &str| {
            invoke_cli(
                &cli,
                Some(f._temp.path()),
                &[name, "--operation-id", &id],
                Some(&f.lease.token),
            )
        };
        let (code, record, _) = call("session-get");
        assert_eq!(code, 0);
        assert_eq!(record["result"]["view"], "debugSteps");
        assert_eq!(record["result"]["state"], "ready");
        assert!(record["result"].get("stops").is_none());
        assert_ne!(call("debug-step-result").0, 0);
        let (code, receipt, stderr) = call("debug-steps-result");
        assert_eq!(code, 0);
        assert_eq!(receipt["result"], expected(&id, n));
        assert_ne!(call("debug-steps-result").0, 0);
        for private in [
            NAME,
            "scale",
            "/review",
            "/tmp",
            "source.c",
            "registers",
            "int main",
            "stepIn",
        ] {
            assert!(!receipt.to_string().contains(private));
            assert!(!stderr.contains(private));
        }
        let closed = f.command(status(&sub)).unwrap();
        assert_eq!(closed["items"][0]["state"], "consumed");
        assert_eq!(closed["current"], Value::Null);
        assert_eq!(fs::read_to_string(&canary).unwrap(), "quit 73\n");
        assert_eq!(fs::read_to_string(f.tree.join(NAME)).unwrap(), FILE);
        assert!(!f.tree.join("approved-c").exists());
        socket.stop();
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux. Cancellation, lease and source changes must retire the real series"]
async fn orchestration_native_debug_steps_stop_or_changed_authority_never_releases_a_prefix() {
    hosted();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for cause in [
        "cancel",
        "subscriber",
        "vault",
        "replace",
        "lease",
        "withdraw",
    ] {
        let (f, sub) = fresh();
        let socket = Listener::start(&f.owner).unwrap();
        let id = launch(&f, &sub, 4).await;
        if cause != "cancel" {
            ready(&f, &sub, &id, 4).await;
        }
        let mut tokens = vec![f.lease.token.clone()];
        match cause {
            "subscriber" => assert!(f.owner.unsubscribe(&sub)),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "replace" => {
                fs::rename(f.tree.join(NAME), f.tree.join("saved.c")).unwrap();
                create_source(&f);
                fs::write(f.tree.join(NAME), FILE).unwrap();
            }
            "lease" => tokens.push(rotate(&f).token),
            _ => {
                let decision = f
                    .command(sample(&sub, json!({"type":"stop","operationId":id})))
                    .unwrap();
                assert_eq!(
                    decision["status"],
                    if cause == "withdraw" {
                        "revoked"
                    } else {
                        "cancelling"
                    }
                );
            }
        }
        for token in &tokens {
            for cmd in ["debug-steps-result", "debug-step-result"] {
                let (code, answer, stderr) = invoke_cli(
                    &cli,
                    Some(f._temp.path()),
                    &[cmd, "--operation-id", &id],
                    Some(token),
                );
                assert_ne!(code, 0, "{cause}");
                assert!(answer.get("result").is_none_or(Value::is_null));
                for hidden in [NAME, "total", "scale", "stops", "/review"] {
                    assert!(!stderr.contains(hidden));
                    assert!(!answer.to_string().contains(hidden));
                }
            }
        }
        timeout(Duration::from_secs(35), async {
            loop {
                let state: String = f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .query_row(
                        "SELECT state FROM worker_session_receipts WHERE operation_id=?1",
                        [&id],
                        |r| r.get(0),
                    )
                    .unwrap();
                if matches!(
                    state.as_str(),
                    "revoked" | "interrupted" | "cancelled" | "unconfirmed"
                ) {
                    break;
                }
                assert!(matches!(state.as_str(), "reading" | "cancelling" | "ready"));
                sleep(Duration::from_millis(65)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read_to_string(f.tree.join(NAME)).unwrap(), FILE);
        assert!(!f.tree.join("approved-c").exists());
        socket.stop();
    }
}
