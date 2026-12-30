//! Hosted Linux only. The real compiler and GDB must stop at the chosen
//! line in a new namespace and exit before the matching CLI can claim.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
use tokio::time::{Duration, sleep, timeout};

fn environment() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(debug_available());
}

async fn launch(f: &Fixture, sub: &str) -> String {
    let view =
        sessions::execute_workspace(f.owner.clone(), "main", f.request(sample(sub, inspect())))
            .await
            .unwrap();
    let approved = review(f, sub);
    let obsolete = sample(sub, json!({"type":"withdraw","review":view["review"]}));
    assert!(f.command(obsolete).is_err());
    let request = sample(sub, approved);
    let reply = sessions::execute_workspace(f.owner.clone(), "main", f.request(request.clone()))
        .await
        .unwrap();
    assert_eq!(reply["status"], "started");
    assert!(f.command(request).is_err());
    reply["operationId"].as_str().unwrap().to_owned()
}

async fn await_sample(f: &Fixture, sub: &str, id: &str) -> Value {
    timeout(Duration::from_secs(45), async {
        loop {
            let state = f.command(sample(sub, json!({"type":"status"}))).unwrap();
            let item = &state["items"][0];
            assert_eq!(item["operationId"], id);
            for private in [NAME, "total", "scale", "/review", "/tmp", "after", "before"] {
                assert!(!item.to_string().contains(private));
            }
            let current = &state["current"];
            if item["state"] == "ready" {
                assert_eq!(current["state"], "ready");
                assert_eq!(current["operationId"], id);
                return current["sample"].clone();
            }
            assert_eq!(item["state"], "reading", "{item}");
            assert!(current.get("sample").is_none());
            sleep(Duration::from_millis(75)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with GDB 15 DAP, GCC, bwrap, an isolated QA build and its CLI"]
async fn orchestration_native_debug_one_c_breakpoint_and_step_release_only_the_selected_integer_once()
 {
    environment();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let (f, sub) = fixture();
    let host = f.tree.join("launch.py");
    fs::write(&host, "raise SystemExit(41)").unwrap();
    fs::write(f.tree.join(".gdbinit"), "quit 41\n").unwrap();
    let socket = Listener::start(&f.owner).unwrap();
    let id = launch(&f, &sub).await;
    let result = await_sample(&f, &sub, &id).await;
    assert_eq!(
        result,
        json!({"operationId":id,"action":DEBUG,"line":4,"nextLine":5,"variable":"total","before":21,"after":42})
    );
    let call = |cmd: &str| {
        invoke_cli(
            &cli,
            Some(f._temp.path()),
            &[cmd, "--operation-id", &id],
            Some(&f.lease.token),
        )
    };
    let (code, public, _) = call("session-get");
    assert_eq!(code, 0);
    assert_eq!(public["result"]["state"], "ready");
    assert!(public["result"].get("before").is_none());
    assert_ne!(call("definition-result").0, 0);
    let (code, answer, stderr) = call("debug-step-result");
    assert_eq!(code, 0);
    assert_eq!(answer["result"], result);
    for secret in [
        NAME,
        "scale",
        "/review",
        "/tmp/approved-c",
        "source.c",
        "registers",
        "int main",
    ] {
        assert!(!answer.to_string().contains(secret));
        assert!(!stderr.contains(secret));
    }
    assert_ne!(call("debug-step-result").0, 0);
    let history = f.command(sample(&sub, json!({"type":"status"}))).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    assert_eq!(history["current"], Value::Null);
    assert_eq!(fs::read_to_string(f.tree.join(NAME)).unwrap(), PUBLIC);
    assert_eq!(fs::read_to_string(host).unwrap(), "raise SystemExit(41)");
    assert!(!f.tree.join("approved-c").exists());
    socket.stop();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux. Real revoked and cancelled debug operations must not release a partial or stale step"]
async fn orchestration_native_debug_cancellation_and_authority_loss_preserve_the_original_c_source()
{
    environment();
    for cause in ["cancel", "lock", "subscriber", "swap", "withdraw-ready"] {
        let (f, sub) = fixture();
        let id = launch(&f, &sub).await;
        if cause != "cancel" {
            let _ = await_sample(&f, &sub, &id).await;
        }
        match cause {
            "lock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "subscriber" => assert!(f.owner.unsubscribe(&sub)),
            "swap" => {
                fs::rename(f.tree.join(NAME), f.tree.join("saved.c")).unwrap();
                create_source(&f);
            }
            _ => {
                let stopped = f
                    .command(sample(&sub, json!({"type":"stop","operationId":id})))
                    .unwrap();
                assert_eq!(
                    stopped["status"],
                    if cause == "cancel" {
                        "cancelling"
                    } else {
                        "revoked"
                    }
                );
            }
        }
        assert!(!f.invoke(claim(&id)).ok);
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
                    "revoked" | "cancelled" | "unconfirmed" | "interrupted"
                ) {
                    break;
                }
                assert!(matches!(state.as_str(), "cancelling" | "ready" | "reading"));
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert!(!f.invoke(claim(&id)).ok);
        assert_eq!(fs::read_to_string(f.tree.join(NAME)).unwrap(), PUBLIC);
        assert!(!f.tree.join("approved-c").exists());
    }
}
