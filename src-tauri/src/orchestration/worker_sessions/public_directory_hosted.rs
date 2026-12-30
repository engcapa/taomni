//! Real Linux UDS and matching companion only on an isolated hosted runner.
//! All saved profiles belong to the disposable test. No browser is started.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Needs an isolated Linux runner, matching taomni-cli, real UDS and a separate SQLite WAL editor"]
async fn orchestration_native_directory_worker_pages_then_selects_one_authorized_name() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in [
        "first", "last", "lost", "cancel", "edit", "aba", "opened", "lease", "withdraw", "owner",
        "vault",
    ] {
        let local = directory();
        db::init_db(&local.core).unwrap();
        local
            .core
            .execute_batch("PRAGMA journal_mode=WAL;")
            .unwrap();
        let editor = Connection::open(local.f.temp.path().join("taomni.db")).unwrap();
        let ids = sessions(&local, 3);
        let records = db::list_sessions(&editor, None).unwrap();
        assert_eq!(records.len(), 3);
        assert!(
            records
                .iter()
                .all(|x| x.last_connected_at.is_none() && x.host == "http://127.0.0.1:5173/")
        );
        let row = records
            .iter()
            .find(|x| x.name == "Dev · Example 2")
            .unwrap();
        let listener = Listener::start(&local.f.owner).unwrap();
        let (_, op) = ready(&local, &ids).await;
        let token = &local.f.lease.token;
        let run = |args: &[&str], lease: &str| {
            let (code, reply, stderr) =
                invoke_cli(&binary, Some(local.f.temp.path()), args, Some(lease));
            for marker in ["Dev ·", "Example", "127.0.0.1", "secret-title", &row.id] {
                assert!(!stderr.contains(marker));
            }
            if code != 0 {
                private(&local, &reply);
            }
            (code, reply)
        };
        let (code, status) = run(&["session-list"], token);
        assert_eq!(code, 0);
        assert_eq!(status["result"]["items"][0]["operationId"], op);
        assert_eq!(status["result"]["items"][0]["action"], PUBLIC_DIRECTORY);
        private(&local, &status);
        for blocked in ["session-public-name", "session-public-names"] {
            assert_ne!(run(&[blocked, "--operation-id", &op], token).0, 0);
        }
        let start = ["session-directory-list", "--operation-id", op.as_str()];
        let (code, first) = run(&start, token);
        assert_eq!(code, 0);
        private(&local, &first);
        assert_eq!(first["result"]["items"][0]["purpose"], "frontend");
        assert_eq!(first["result"]["items"][1]["purpose"], "api");
        assert_eq!(history(&local)[0]["pagesReleased"], 1);
        assert_ne!(run(&start, token).0, 0);
        let after = first["result"]["nextCursor"].as_str().unwrap();
        let next = [
            "session-directory-list",
            "--operation-id",
            op.as_str(),
            "--after",
            after,
        ];
        let first_key = first["result"]["items"][1]["entry"].as_str().unwrap();
        let mut choice = [
            "session-directory-get",
            "--operation-id",
            op.as_str(),
            "--entry",
            first_key,
            "--purpose",
            "frontend",
        ];
        assert_ne!(run(&choice, token).0, 0);
        choice[6] = "api";
        match mode {
            "edit" | "aba" => {
                let mut changed = (*row).clone();
                changed.name = "Dev · secret-title".into();
                db::save_session(&editor, &changed).unwrap();
                if mode == "aba" {
                    db::save_session(&editor, row).unwrap();
                }
            }
            "opened" => db::update_last_connected(&editor, &row.id, now_ms() / 1000).unwrap(),
            "cancel" => assert_eq!(
                owner(&local, json!({"type":"cancel","operationId":op})).unwrap()["status"],
                "revoked"
            ),
            "lease" => {
                let fresh = local.replace_lease();
                assert_ne!(run(&choice, &fresh.token).0, 0);
                assert_ne!(run(&next, &fresh.token).0, 0);
            }
            "owner" => assert!(local.f.owner.unsubscribe(&local.subscription)),
            "withdraw" => assert_eq!(
                local
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
                        [&ids[2]]
                    )
                    .unwrap(),
                1
            ),
            "vault" => {
                local.f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "first" | "last" | "lost" => (),
            _ => unreachable!(),
        }
        let (code, second) = run(&next, token);
        if matches!(mode, "first" | "last" | "lost") {
            assert_eq!(code, 0);
            private(&local, &second);
            assert_eq!(second["result"]["after"], after);
            assert!(second["result"]["nextCursor"].is_null());
            assert_eq!(second["result"]["items"][0]["purpose"], "docs");
            assert_eq!(history(&local)[0]["pagesReleased"], 2);
            if mode == "last" {
                choice[4] = second["result"]["items"][0]["entry"].as_str().unwrap();
                choice[6] = "docs";
            }
            let (code, reply) = run(&choice, token);
            assert_eq!(code, 0);
            if mode != "lost" {
                local.private(&reply, true);
                let name = if mode == "last" {
                    "Dev · Example 2"
                } else {
                    "Dev · Example 1"
                };
                assert_eq!(
                    reply["result"],
                    json!({"action":PUBLIC_DIRECTORY,"view":VIEW,"operationId":op,
                    "entry":choice[4],"purpose":choice[6],"profile":{"name":name,"protocol":"Browser",
                    "developmentOnly":true,"hasCredentials":false}})
                );
            }
            drop(reply);
            assert_eq!(history(&local)[0]["state"], "consumed");
        } else {
            assert_ne!(code, 0, "{mode}");
            assert_ne!(run(&choice, token).0, 0);
        }
        assert_ne!(run(&choice, token).0, 0);
        assert_ne!(run(&next, token).0, 0);
        for original in &records {
            let current = db::get_session(&editor, &original.id).unwrap();
            assert_eq!(
                current.name,
                if mode == "edit" && row.id == original.id {
                    "Dev · secret-title"
                } else {
                    original.name.as_str()
                }
            );
            assert_eq!(current.host, original.host);
            assert_eq!(
                current.last_connected_at.is_some(),
                mode == "opened" && original.id == row.id
            );
        }
        listener.stop();
        assert!(
            !local
                .f
                .temp
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
    }
}
