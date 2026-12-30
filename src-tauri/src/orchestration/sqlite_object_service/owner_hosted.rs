//! Matching CLI and isolated disposable UDS. No external database or server.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Hosted Linux only with a matching CLI and an isolated Unix socket"]
async fn orchestration_native_sqlite_worker_withdraw_and_consumption_have_distinct_owner_receipts()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let f = Fixture::with_persistence(true);
    let socket = Listener::start(&f.service).unwrap();
    let mut closed = Vec::new();
    for state in ["withdrawn", "consumed"] {
        let run = |ticket: Option<&str>| {
            let mut args = vec![
                "sqlite-describe",
                "--db-path",
                "data.db",
                "--table",
                "items",
            ];
            if let Some(id) = ticket {
                args.extend(["--approval-id", id]);
            }
            let (code, reply, err) =
                invoke_cli(&binary, Some(f._dir.path()), &args, Some(&f.lease.token));
            for text in [
                "private_row",
                "private_default",
                "private_column",
                "unselected",
                "sqlite.table.receipt.v1",
            ] {
                assert!(!reply.to_string().contains(text) && !err.contains(text));
            }
            assert!(!err.contains("primaryKeyOrder"));
            if code != 0 || ticket.is_none() {
                assert!(reply["result"].get("columns").is_none());
                assert!(!reply.to_string().contains("primaryKeyOrder"));
            }
            (code, reply)
        };
        let (code, request) = run(None);
        assert_eq!(code, 0);
        let details = &request["result"];
        assert_eq!(details["state"], "approval_required");
        let id = details["approvalId"].as_str().unwrap();
        let decision = json!({"approvalId":id,"expectedRevision":1,"expectedOwnerLabel":"main",
            "previewHash":details["previewHash"],"decision":"allow"});
        f.approve(&format!("hosted-{state}"), &decision);
        let query = ask(&f, id);
        let pending = call(&f, &query).await.unwrap();
        status(&pending, "pending");
        let stop = withdraw(&query, &pending);
        if state == "withdrawn" {
            drop(call(&f, &stop).await.unwrap());
            assert_ne!(run(Some(id)).0, 0);
        } else {
            let (code, result) = run(Some(id));
            assert_eq!(code, 0);
            assert_eq!(result["result"]["state"], "completed");
            assert_eq!(result["result"]["columnCount"], 2);
            assert_eq!(result["result"]["columns"][1]["name"], "name");
            drop(result);
        }
        assert!(call(&f, &stop).await.is_err());
        assert_ne!(run(Some(id)).0, 0);
        status(&call(&f, &query).await.unwrap(), state);
        closed.push((id.to_owned(), state));
    }
    socket.stop();
    assert!(!f._dir.path().join("orchestration.discovery.json").exists());
    let f = restart(f);
    for (id, state) in closed {
        status(&call(&f, &ask(&f, &id)).await.unwrap(), state);
    }
}
