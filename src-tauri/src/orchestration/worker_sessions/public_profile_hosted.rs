//! Hosted only. The real companion must reject a changed ordinary editor
//! row, orphaned authorization, new lease and duplicate collection.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Requires an isolated hosted Linux profile with a matching CLI, SQLite WAL and real UDS"]
async fn orchestration_native_public_session_name_cli_uses_the_original_editor_and_one_lease_only()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in [
        "owner",
        "change",
        "aba",
        "withdraw",
        "another-lease",
        "connected",
    ] {
        let local = Local::new(PUBLIC_PROFILE);
        db::init_db(&local.core).unwrap();
        local
            .core
            .execute_batch("PRAGMA journal_mode=WAL;")
            .unwrap();
        let editor = Connection::open(local.f.temp.path().join("taomni.db")).unwrap();
        let id = local.save("Atlas local");
        let row = db::list_sessions(&editor, None).unwrap().remove(0);
        assert_eq!(row.name, "Dev · Atlas local");
        assert_eq!(row.host, "http://127.0.0.1:5173/");
        assert!(row.last_connected_at.is_none());
        let listener = Listener::start(&local.f.owner).unwrap();
        let (review, op) = local.ready(&id).await;
        let run = |args: &[&str], lease: &str| {
            invoke_cli(&binary, Some(local.f.temp.path()), args, Some(lease))
        };
        let token = &local.f.lease.token;
        let (code, listed, _) = run(&["session-list"], token);
        assert_eq!(code, 0);
        assert_eq!(listed["result"]["items"][0]["operationId"], op);
        local.private(&listed, false);
        let (code, item, _) = run(&["session-get", "--operation-id", &op], token);
        assert_eq!(code, 0);
        assert_eq!(item["result"], listed["result"]["items"][0]);
        local.private(&item, false);
        let args = ["session-public-name", "--operation-id", &op];
        let (code, wrong, _) = run(&["session-public-name", "--operation-id", &id], token);
        assert_ne!(code, 0);
        local.private(&wrong, false);
        match mode {
            "change" | "aba" => {
                let mut edited = row.clone();
                edited.name = "Dev · secret-title".into();
                db::save_session(&editor, &edited).unwrap();
                if mode == "aba" {
                    db::save_session(&editor, &row).unwrap();
                }
            }
            "withdraw" => {
                let n = local
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
                        [&id],
                    )
                    .unwrap();
                assert_eq!(n, 1);
            }
            "connected" => db::update_last_connected(&editor, &row.id, now_ms() / 1000).unwrap(),
            "another-lease" => {
                let other = local.replace_lease();
                let (code, wrong, _) = run(&args, &other.token);
                assert_ne!(code, 0);
                local.private(&wrong, false);
            }
            "owner" => {}
            _ => unreachable!(),
        }
        let (code, result, stderr) = run(&args, token);
        assert!(
            !stderr.contains("Atlas") && !stderr.contains("127.0.0.1") && !stderr.contains(&row.id)
        );
        if mode == "owner" {
            assert_eq!(code, 0);
            assert_eq!(
                result["result"],
                json!({"action":PUBLIC_PROFILE,"operationId":op,
                "profile":review["projection"]})
            );
            assert_eq!(local.history()[0]["state"], "consumed");
            local.private(&result, true);
        } else {
            assert_ne!(code, 0, "{mode}");
            assert_ne!(local.history()[0]["state"], "consumed");
            local.private(&result, false);
        }
        let (code, repeated, _) = run(&args, token);
        assert_ne!(code, 0);
        local.private(&repeated, false);
        let unchanged = db::get_session(&editor, &row.id).unwrap();
        assert_eq!(unchanged.host, row.host);
        assert_eq!(
            unchanged.name,
            if mode == "change" {
                "Dev · secret-title"
            } else {
                "Dev · Atlas local"
            }
        );
        assert_eq!(unchanged.last_connected_at.is_some(), mode == "connected");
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
