//! Exercise person-only undo through the same active worker and grant as the
//! domain authorization regression. No direct access to private storage.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn worker_undo(
    service: &OrchestrationService,
    worker: &AuthenticatedPrincipal,
    root: &std::path::Path,
) {
    let digest = |value: &str| hex::encode(Sha256::digest(value.as_bytes()));
    let approve = |id: &str, hash: &str| {
        let response = exec(
            service,
            &human(),
            &format!("decide-{id}"),
            "approval.decide",
            json!({
                "approvalId":id,"expectedRevision":1,"expectedOwnerLabel":"main","previewHash":hash,"decision":"allow"
            }),
        );
        assert!(response.ok, "{response:?}");
    };
    let send = |id: &str, args| exec(service, worker, id, "domain.execute", args);
    let mut args = json!({"action":"document.edit","path":"ticket.md","content":"replacement",
        "reviewDocument":true,"expectedSha256":digest("approved")});
    let proposal = send("worker-propose", args.clone());
    assert!(proposal.ok, "{proposal:?}");
    let preview = proposal.result.unwrap();
    assert_eq!(preview["state"], "approval_required");
    assert!(!send("worker-propose", args.clone()).ok);
    assert_eq!(
        std::fs::read_to_string(root.join("ticket.md")).unwrap(),
        "approved"
    );
    args["approvalId"] = preview["approvalId"].clone();
    assert!(!send("worker-before", args.clone()).ok);
    approve(
        preview["approvalId"].as_str().unwrap(),
        preview["previewHash"].as_str().unwrap(),
    );
    let mut changed = args.clone();
    changed["content"] = json!("unreviewed");
    assert!(!send("worker-tamper", changed).ok);
    let path = root.join("ticket.md");
    let old = root.join("original.md");
    std::fs::rename(&path, &old).unwrap();
    std::fs::write(&path, "approved").unwrap();
    assert!(!send("worker-replaced", args.clone()).ok);
    std::fs::rename(old, path).unwrap();
    let edit = send("worker-edit", args);
    assert!(edit.ok, "{edit:?}");
    let receipt = edit.result.unwrap();
    assert_eq!(receipt["path"], "ticket.md");
    assert!(receipt["undoId"].is_string());
    assert!(receipt.get("undoBackupPath").is_none());
    use crate::orchestration::document_undo::history;
    let task = service
        .with_store(|s| {
            Ok(s.conn
                .query_row(
                    "SELECT task_id FROM dispatches WHERE id=?1",
                    [worker.dispatch_id.as_deref().unwrap()],
                    |r| r.get::<_, String>(0),
                )
                .unwrap())
        })
        .unwrap();
    let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
    let inspect = |window, task| history::read(service, window, epoch, service.generation(), task);
    assert!(inspect("other", &task).is_err());
    assert!(history::read(service, "main", epoch + 1, service.generation(), &task).is_err());
    assert_eq!(inspect("main", "unrelated").unwrap()["items"], json!([]));
    let page = inspect("main", &task).unwrap();
    assert_eq!(page["items"][0]["state"], "ready");
    assert_eq!(page["items"][0]["path"], "ticket.md");
    assert_eq!(page["items"][0]["id"], receipt["undoId"]);
    for private in [
        "replacement",
        "approved",
        "binding",
        "document-undo",
        &digest("approved"),
        root.to_str().unwrap(),
    ] {
        assert!(!page.to_string().contains(private));
    }
    let mut undo = json!({"action":"document.edit","path":"ticket.md","undoId":receipt["undoId"],
        "expectedSha256":digest("replacement"),"restoreSha256":digest("approved")});
    let mut check = undo.clone();
    check["undoStatus"] = json!(true);
    let before = send("worker-observe", check.clone());
    assert!(before.ok, "{before:?}");
    assert_eq!(
        before.result.unwrap(),
        json!({"undoStatus":"ready","readOnly":true})
    );
    assert!(!send("worker-observe", check.clone()).ok);
    let request = send("worker-review", undo.clone());
    assert!(request.ok, "{request:?}");
    assert!(!send("worker-review", undo.clone()).ok);
    let pending = request.result.unwrap();
    assert_eq!(pending["state"], "approval_required");
    assert_eq!(
        std::fs::read_to_string(root.join("ticket.md")).unwrap(),
        "replacement"
    );
    let id = pending["approvalId"].as_str().unwrap();
    service
        .commit(|store| {
            let main = store.build_snapshot_for_window("main-sub".into(), "main", true)?;
            let approval = main
                .approvals
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == id)
                .unwrap();
            let task = main
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == approval["taskId"])
                .unwrap();
            assert!(task["branch"].is_string());
            assert_eq!(approval["preview"]["branch"], task["branch"]);
            assert_eq!(approval["preview"]["target"], approval["targetId"]);
            assert_eq!(approval["preview"]["scope"], "document.undo.once");
            assert!(approval["personOnly"].as_bool().unwrap());
            for (window, private) in [("other", true), ("main", false)] {
                let snap = store.build_snapshot_for_window("other-sub".into(), window, private)?;
                assert!(!snap.approvals.to_string().contains(id));
            }
            assert!(
                store
                    .transfer_approval_owner(id, "other", now_ms())
                    .is_err()
            );
            Ok(())
        })
        .unwrap();
    undo["approvalId"] = pending["approvalId"].clone();
    assert!(!send("worker-pending", undo.clone()).ok);
    approve(
        pending["approvalId"].as_str().unwrap(),
        pending["previewHash"].as_str().unwrap(),
    );
    let mut changed = undo.clone();
    changed["path"] = json!("other.md");
    assert!(!send("worker-other", changed).ok);
    let restored = send("worker-confirm", undo.clone());
    assert!(restored.ok, "{restored:?}");
    assert_eq!(restored.result.unwrap()["restored"], true);
    assert_eq!(
        std::fs::read_to_string(root.join("ticket.md")).unwrap(),
        "approved"
    );
    assert!(!send("worker-twice", undo).ok);
    assert_eq!(
        inspect("main", &task).unwrap()["items"][0]["state"],
        "restored"
    );
    assert_eq!(
        send("worker-observe-after", check).result.unwrap()["undoStatus"],
        "restored"
    );
}
