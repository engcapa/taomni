//! Hosted Linux only. Exercise actual worker UDS delivery without allowing
//! the calling process to supply the approved path or a pagination cursor.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux, isolated worktree fixture, UDS listener and matching CLI"]
async fn orchestration_native_selected_directory_releases_only_the_approved_names_once() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in ["consume", "replace", "revoke", "close"] {
        let (f, sub) = fresh();
        let socket = Listener::start(&f.owner).unwrap();
        let view = sessions::execute_workspace(
            f.owner.clone(),
            "main",
            f.request(selection(&f, &sub, folder(DIR, FILE, 2))),
        )
        .await
        .unwrap();
        assert_eq!(view["names"], json!(["Alpha.c", "z.txt"]));
        let selected = selection(&f, &sub, consent(&view));
        let started =
            sessions::execute_workspace(f.owner.clone(), "main", f.request(selected.clone()))
                .await
                .unwrap();
        assert_eq!(started["status"], "started");
        let id = started["operationId"].as_str().unwrap();
        assert!(f.command(selected).is_err());
        ready(&f, &sub, id).await;
        let call =
            |args: &[&str]| invoke_cli(&cli, Some(f._temp.path()), args, Some(&f.lease.token));
        let (code, state, _) = call(&["session-get", "--operation-id", id]);
        assert_eq!(code, 0);
        assert_eq!(state["result"]["state"], "ready");
        assert_eq!(state["result"]["action"], SELECTED_LIST);
        assert_eq!(state["result"].as_object().unwrap().len(), 4);
        assert_ne!(call(&["file-list", "--path", "."]).0, 0);
        let receive = || call(&["directory-names", "--operation-id", id]);
        match mode {
            "consume" => {}
            "replace" => {
                let path = f.tree.join(DIR).join("Alpha.c");
                fs::rename(&path, f.tree.join(DIR).join(".former")).unwrap();
                file(&path);
            }
            "revoke" => assert_eq!(inspect(&f, &sub, stop(id)).unwrap()["status"], "revoked"),
            "close" => {
                assert!(f.owner.unsubscribe_window(&sub, "main"));
            }
            _ => unreachable!(),
        }
        let (code, value, stderr) = receive();
        if mode == "consume" {
            assert_eq!(code, 0);
            assert_eq!(value["result"], result(id));
            assert_eq!(history(&f, &sub)[0]["state"], "consumed");
        } else {
            assert_ne!(code, 0);
            assert!(!value.to_string().contains("Alpha.c"));
            assert!(!value.to_string().contains("z.txt"));
        }
        for private in [
            DIR,
            "/tmp/",
            "examples",
            "credentials",
            "notes token",
            BODY,
            "inside.txt",
            ".hidden",
        ] {
            assert!(!value.to_string().contains(private));
            assert!(!state.to_string().contains(private));
            assert!(!stderr.contains(private));
        }
        assert_ne!(receive().0, 0);
        socket.stop();
    }
}
