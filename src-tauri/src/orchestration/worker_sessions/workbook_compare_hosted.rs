//! The checked-in public fixture stands in for the picker selection here.
//! OS dialog ownership and OS cancellation require a separate QA build.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

#[tokio::test]
#[ignore = "Hosted Linux only with a matching CLI and an isolated Unix socket"]
async fn orchestration_native_workbook_differences_use_one_bound_lease_and_no_source_values() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for case in [
        "owner",
        "discarded",
        "replacement",
        "aba",
        "withdraw",
        "new-lease",
        "changed",
    ] {
        let book = Local::new(CELL_DIFFERENCES);
        let socket = Listener::start(&book.f.owner).unwrap();
        let (view, id) = ready(&book).await;
        let run = |args: &[&str]| {
            let (status, reply, stderr) = invoke_cli(
                &binary,
                Some(book.f.temp.path()),
                args,
                Some(&book.f.lease.token),
            );
            private(&reply);
            redacted(&json!(stderr));
            let raw = reply.to_string();
            for text in [
                "Totals",
                "Product",
                "Monitor",
                "\"before\"",
                "\"after\"",
                view["proposal"].as_str().unwrap(),
                view["review"].as_str().unwrap(),
            ] {
                assert!(
                    !raw.contains(text),
                    "forbidden content in an independent result"
                );
            }
            (status, reply)
        };
        let (code, list) = run(&["session-list"]);
        assert_eq!(code, 0);
        redacted(&list);
        let item = &list["result"]["items"][0];
        assert_eq!(item["operationId"], id);
        assert_eq!(item["action"], CELL_DIFFERENCES);
        assert_eq!(item["state"], "ready");
        let (code, status) = run(&["session-get", "--operation-id", &id]);
        assert_eq!(code, 0);
        assert_eq!(&status["result"], item);
        assert_ne!(run(&["workbook-cells", "--operation-id", &id]).0, 0);
        assert_eq!(rows(&book)[0]["state"], "ready");
        match case {
            "replacement" => sample(&book.file, SAMPLE),
            "changed" => sample(
                &book.file,
                &mutate("xl/sharedStrings.xml", "<t>Region</t>", "<t>Changed</t>"),
            ),
            "aba" => {
                fs::write(&book.file, b"changed").unwrap();
                fs::write(&book.file, SAMPLE).unwrap();
            }
            "withdraw" => {
                let closed = call(&book, json!({"type":"cancel","operationId":id})).unwrap();
                assert_eq!(closed["status"], "revoked");
            }
            "new-lease" => lifecycle::replace_lease(&book),
            "owner" | "discarded" => (),
            _ => unreachable!(),
        }
        let args = ["workbook-differences", "--operation-id", &id];
        let (code, answer) = run(&args);
        match case {
            "owner" => {
                assert_eq!(code, 0);
                assert_eq!(
                    answer["result"],
                    json!({"operationId":id,"action":CELL_DIFFERENCES,"range":"A1:B4","differences":expected()})
                );
                assert_eq!(rows(&book)[0]["state"], "consumed");
            }
            "discarded" => {
                assert_eq!(code, 0);
                drop(answer);
                assert_eq!(rows(&book)[0]["state"], "consumed");
            }
            _ => {
                assert_ne!(code, 0);
                redacted(&answer);
                assert_ne!(rows(&book)[0]["state"], "consumed");
            }
        }
        let (code, replay) = run(&args);
        assert_ne!(code, 0);
        redacted(&replay);
        socket.stop();
        assert!(
            !book
                .f
                .temp
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
    }
}
