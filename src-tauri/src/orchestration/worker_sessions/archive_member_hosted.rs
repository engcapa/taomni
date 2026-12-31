//! Disposable Linux runner. Exercise the production Unix listener and CLI
//! separately from the operating system chooser and native owner interface.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Matched Linux CLI and disposable Unix socket on hosted runner"]
async fn orchestration_native_archive_members_only_deliver_the_reviewed_names_once() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in [
        "original",
        "discarded",
        "cancel",
        "replacement",
        "unselected",
        "aba",
        "new-lease",
        "unsubscribed",
        "grant",
    ] {
        let doc = local();
        let socket = Listener::start(&doc.f.owner).unwrap();
        let (view, id) = ready(&doc).await;
        let run = |args: &[&str]| {
            let (code, value, stderr) = invoke_cli(
                &binary,
                Some(doc.f.temp.path()),
                args,
                Some(&doc.f.lease.token),
            );
            redacted(&json!(stderr));
            let raw = value.to_string();
            for text in [
                "plan.zip",
                "Member body",
                "catalog.csv",
                "unapproved",
                "\"memberNumbers\"",
                "\"source\"",
                "\"proposal\"",
                "\"file\"",
                "\"subscriptionId\"",
                "\"review\"",
                view["review"].as_str().unwrap(),
                view["proposal"].as_str().unwrap(),
                view["file"]["digest"].as_str().unwrap(),
                doc.file.to_str().unwrap(),
            ] {
                assert!(!raw.contains(text), "unauthorized archive projection");
            }
            (code, value)
        };
        let (code, list) = run(&["session-list"]);
        assert_eq!(code, 0);
        redacted(&list);
        let row = &list["result"]["items"][0];
        assert_eq!(row["operationId"], id);
        assert_eq!(row["action"], ARCHIVE_MEMBERS);
        assert_eq!(row["state"], "ready");
        let (code, status) = run(&["session-get", "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(&status["result"], row);
        for other in ["word-table-cells", "workbook-cells", "workbook-differences"] {
            let (code, value) = run(&[other, "--operation-id", &id]);
            assert_ne!(code, 0);
            redacted(&value);
        }
        audit(&doc, &id, "ready");
        match mode {
            "original" | "discarded" => (),
            "cancel" => assert_eq!(
                call(&doc, json!({"type":"cancel","operationId":id})).unwrap()["status"],
                "revoked"
            ),
            _ => lifecycle::invalidate(&doc, mode),
        }
        let args = ["archive-members", "--operation-id", &id];
        let (code, response) = run(&args);
        if matches!(mode, "original" | "discarded") {
            assert_eq!(code, 0);
            assert_eq!(response["result"], expected(&id));
            drop(response);
            audit(&doc, &id, "consumed");
        } else {
            assert_ne!(code, 0);
            redacted(&response);
            assert_ne!(lifecycle::state(&doc, &id), "consumed");
        }
        let (again, reply) = run(&args);
        assert_ne!(again, 0);
        redacted(&reply);
        socket.stop();
        assert!(
            !doc.f
                .temp
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
        println!("Verified inert archive {mode}");
    }
}
