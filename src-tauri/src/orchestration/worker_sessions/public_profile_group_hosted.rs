//! Hosted only. Use the real companion against a disposable owner profile.
//! No browser launch, credential lookup or endpoint connection is required.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Requires isolated hosted Linux, matching CLI, real UDS and an independent SQLite WAL editor"]
async fn orchestration_native_public_session_names_cli_rechecks_every_editor_row_and_collects_once()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in [
        "owner", "reverse", "edit", "aba", "withdraw", "lease", "opened", "cancel", "lost",
    ] {
        let local = Local::new(PUBLIC_PROFILES);
        db::init_db(&local.core).unwrap();
        local
            .core
            .execute_batch("PRAGMA journal_mode=WAL;")
            .unwrap();
        let editor = Connection::open(local.f.temp.path().join("taomni.db")).unwrap();
        let mut ids = pair(&local).to_vec();
        if mode == "reverse" {
            for n in 0..6 {
                ids.push(local.save(&format!("Desk {n}")));
            }
            ids.reverse();
        }
        let records = db::list_sessions(&editor, None).unwrap();
        assert_eq!(records.len(), ids.len());
        let row = records
            .iter()
            .find(|row| row.name == "Dev · Beacon lab")
            .unwrap();
        assert!(
            records
                .iter()
                .all(|r| r.last_connected_at.is_none() && r.host == "http://127.0.0.1:5173/")
        );
        let listener = Listener::start(&local.f.owner).unwrap();
        let (offer, op) = ready(&local, &ids).await;
        let run = |args: &[&str], lease: &str| {
            invoke_cli(&binary, Some(local.f.temp.path()), args, Some(lease))
        };
        let token = &local.f.lease.token;
        let (code, list, _) = run(&["session-list"], token);
        assert_eq!(code, 0);
        assert_eq!(list["result"]["items"][0]["operationId"], op);
        private(&local, &list);
        let (code, status, _) = run(&["session-get", "--operation-id", &op], token);
        assert_eq!(code, 0);
        assert_eq!(status["result"], list["result"]["items"][0]);
        private(&local, &status);
        for command in [
            ["session-public-name", "--operation-id", &op],
            ["session-public-names", "--operation-id", &ids[1]],
        ] {
            let (code, wrong, _) = run(&command, token);
            assert_ne!(code, 0);
            private(&local, &wrong);
        }
        let args = ["session-public-names", "--operation-id", op.as_str()];
        match mode {
            "edit" | "aba" => {
                let mut changed = (*row).clone();
                changed.name = "Dev · secret-title".into();
                db::save_session(&editor, &changed).unwrap();
                if mode == "aba" {
                    db::save_session(&editor, row).unwrap();
                }
            }
            "withdraw" => assert_eq!(
                local
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
                        [&ids[1]]
                    )
                    .unwrap(),
                1
            ),
            "lease" => {
                let new = local.replace_lease();
                let (code, wrong, _) = run(&args, &new.token);
                assert_ne!(code, 0);
                private(&local, &wrong);
            }
            "opened" => db::update_last_connected(&editor, &row.id, now_ms() / 1000).unwrap(),
            "cancel" => assert_eq!(
                names(&local, json!({"type":"cancel","operationId":op})).unwrap()["status"],
                "revoked"
            ),
            "owner" | "reverse" | "lost" => {}
            _ => unreachable!(),
        }
        let (code, response, stderr) = run(&args, token);
        for secret in ["Atlas", "Beacon", "127.0.0.1", &row.id] {
            assert!(!stderr.contains(secret));
        }
        if matches!(mode, "owner" | "reverse" | "lost") {
            assert_eq!(code, 0);
            if mode != "lost" {
                assert_eq!(
                    response["result"],
                    json!({"action":PUBLIC_PROFILES,"operationId":op,
                    "profiles":public_profiles(&offer["profiles"])})
                );
                local.private(&response, true);
            }
            drop(response);
            assert_eq!(history(&local)[0]["state"], "consumed");
        } else {
            assert_ne!(code, 0, "{mode}");
            assert_ne!(history(&local)[0]["state"], "consumed");
            private(&local, &response);
        }
        let (code, again, _) = run(&args, token);
        assert_ne!(code, 0);
        private(&local, &again);
        for original in &records {
            let current = db::get_session(&editor, &original.id).unwrap();
            assert_eq!(
                current.name,
                if mode == "edit" && original.id == row.id {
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
