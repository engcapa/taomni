//! Hosted Linux only. Real listener and matching CLI, public fixture
//! through a trusted chooser. System picker handling is a distinct gate.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Hosted Linux only, needs matched CLI and a disposable Unix socket"]
async fn orchestration_native_public_docx_only_delivers_the_exact_approved_region_once() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for mode in [
        "original",
        "discarded",
        "cancel",
        "same-name",
        "outside",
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
            for item in [
                "planning-notes.docx",
                SOURCE,
                "Pilot",
                "\"Task\"",
                "Keep the next page",
                "\"table\"",
                "\"file\"",
                "\"context\"",
                "\"proposal\"",
                view["review"].as_str().unwrap(),
                view["proposal"].as_str().unwrap(),
                doc.file.to_str().unwrap(),
            ] {
                assert!(!raw.contains(item), "unapproved DOCX field released");
            }
            (code, value)
        };
        let (code, list) = run(&["session-list"]);
        assert_eq!(code, 0);
        redacted(&list);
        let row = &list["result"]["items"][0];
        assert_eq!(row["operationId"], id);
        assert_eq!(row["action"], WORD_TABLE);
        assert_eq!(row["state"], "ready");
        let (code, status) = run(&["session-get", "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(&status["result"], row);
        for other in ["workbook-cells", "workbook-differences"] {
            let (code, value) = run(&[other, "--operation-id", &id]);
            assert_ne!(code, 0);
            redacted(&value);
        }
        assert_eq!(rows(&doc)[0]["state"], "ready");
        assert_preserved(&doc, &id, "ready");
        match mode {
            "original" | "discarded" => (),
            "cancel" => assert_eq!(
                call(&doc, json!({"type":"cancel","operationId":id})).unwrap()["status"],
                "revoked"
            ),
            "same-name" => sample(&doc.file, DOC),
            "outside" => lifecycle::change(&doc, &[(">Pilot<", ">Other<")]),
            "aba" => {
                fs::write(&doc.file, b"other").unwrap();
                fs::write(&doc.file, DOC).unwrap();
            }
            "new-lease" => lifecycle::replace_lease(&doc),
            "unsubscribed" => assert!(doc.f.owner.unsubscribe(&doc.sub)),
            "grant" => lifecycle::revoke(&doc),
            _ => unreachable!(),
        }
        let args = ["word-table-cells", "--operation-id", &id];
        let (code, reply) = run(&args);
        if matches!(mode, "original" | "discarded") {
            assert_eq!(code, 0);
            if mode == "original" {
                assert_eq!(reply["result"], expected(&id));
            }
            drop(reply);
            assert_eq!(rows(&doc)[0]["state"], "consumed");
            assert_preserved(&doc, &id, "consumed");
        } else {
            assert_ne!(code, 0);
            redacted(&reply);
            let db = doc.f.owner.store_guard().unwrap();
            let state: String = db
                .conn
                .query_row(
                    "SELECT state FROM worker_session_receipts WHERE operation_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_ne!(state, "consumed");
        }
        let (again, replay) = run(&args);
        assert_ne!(again, 0);
        redacted(&replay);
        socket.stop();
        assert!(
            !doc.f
                .temp
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
    }
}
