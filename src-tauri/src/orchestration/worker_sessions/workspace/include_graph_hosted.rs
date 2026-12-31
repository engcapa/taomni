//! Linux CI only, isolated main-window commands and real worker UDS client.
//! No project command, compiler, Git process or external service is needed.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux, isolated in-process main-window fixture and original UDS CLI"]
async fn orchestration_native_include_graph_confirms_headers_and_delivers_only_numbered_impacts() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for scenario in ["collect", "replace", "cancel", "close", "relock"] {
        let (f, sub) = fresh();
        let socket = Listener::start(&f.owner).unwrap();
        let main = |step: Value| {
            sessions::execute_workspace(f.owner.clone(), "main", f.request(graph(&f, &sub, step)))
        };
        let mut view = main(begin()).await.unwrap();
        assert_eq!(view["graph"]["pending"], json!([WRAPPER, LEAF]));
        for path in [WRAPPER, LEAF] {
            assert_eq!(view["graph"]["pending"][0], path);
            let request = read(&view);
            view = main(request.clone()).await.unwrap();
            assert!(main(request).await.is_err());
        }
        assert_eq!(view["graph"]["pending"], json!([]));
        assert_eq!(view["graph"]["links"], result("")["links"]);
        let consent = accept(&view);
        let opened = main(consent.clone()).await.unwrap();
        assert!(main(consent).await.is_err());
        let id = opened["operationId"].as_str().unwrap();
        ready(&f, &sub, id).await;
        let invoke =
            |argv: &[&str]| invoke_cli(&cli, Some(f._temp.path()), argv, Some(&f.lease.token));
        let (code, list, _) = invoke(&["session-list"]);
        assert_eq!(code, 0);
        assert_eq!(list["result"]["items"][0]["operationId"], id);
        let (code, status, _) = invoke(&["session-get", "--operation-id", id]);
        assert_eq!(code, 0);
        assert_eq!(status["result"]["action"], INCLUDE_GRAPH);
        assert_eq!(status["result"]["state"], "ready");
        assert_eq!(status["result"].as_object().unwrap().len(), 4);
        assert_ne!(invoke(&["directory-names", "--operation-id", id]).0, 0);
        assert_ne!(
            invoke(&["include-graph", "--operation-id", id, "--path", ENTRY]).0,
            0
        );
        match scenario {
            "collect" => {}
            "replace" => {
                fs::rename(f.tree.join(LEAF), f.tree.join("prior")).unwrap();
                write(&f, LEAF, TYPE);
            }
            "cancel" => assert_eq!(main(cancel(id)).await.unwrap()["status"], "revoked"),
            "close" => assert!(f.owner.unsubscribe_window(&sub, "main")),
            "relock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            _ => unreachable!(),
        }
        let collect = || invoke(&["include-graph", "--operation-id", id]);
        let (code, answer, stderr) = collect();
        if scenario == "collect" {
            assert_eq!(code, 0);
            assert_eq!(answer["result"], result(id));
            assert_eq!(history(&f, &sub)[0]["state"], "consumed");
        } else {
            assert_ne!(code, 0);
            assert!(answer.get("result").is_none_or(Value::is_null));
        }
        for hidden in [
            ENTRY,
            SECOND,
            WRAPPER,
            LEAF,
            "ResultType",
            "return 7",
            "/tmp/",
            "sha256",
            "targetDigest",
        ] {
            for packet in [&list, &status, &answer] {
                assert!(!packet.to_string().contains(hidden));
            }
            assert!(!stderr.contains(hidden));
        }
        assert_ne!(collect().0, 0);
        socket.stop();
    }
}
