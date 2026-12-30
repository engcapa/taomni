//! Hosted only. Exercise real managed actor and NTFS or macOS project files.
//! These callbacks test selection processing. The native OS picker and host
//! window interaction still require their own matching QA evidence.
use super::*;
use std::path::Path;

const CONTENT: &str = "Fresh public excerpt 第二轮";

#[tokio::test]
#[ignore = "Requires the original installed offline worker, a new text file and a real rotated lease"]
async fn orchestration_native_offline_turn_file_flows_only_to_the_original_program() {
    let pin = Pin::configured().unwrap();
    assert!(!pin.workspace_snapshot());
    trial(&pin.name, true, false, Some(true), true, true).await;
}

#[tokio::test]
#[ignore = "Requires the original reviewed snapshot and a later inline transfer on the same actor"]
async fn orchestration_native_offline_turn_file_keeps_the_original_snapshot_unchanged() {
    let pin = Pin::configured().unwrap();
    assert!(pin.workspace_snapshot());
    trial(&pin.name, true, false, Some(true), true, true).await;
}

pub(super) fn selected(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    project: &Path,
    view: &Value,
) -> Value {
    let selected = project.join("approved-later-qa.md");
    std::fs::write(&selected, CONTENT).unwrap();
    let invoke = |label: &str, cancel: bool| {
        let request = serde_json::from_value(json!({
            "generation":view["generation"],"runId":view["runId"],"taskId":view["taskId"],
            "dispatchId":view["dispatchId"],"peerRef":view["peerRef"],"revision":view["revision"],
            "action":{"type":"pickTurnFile","review":view["review"]}
        }))
        .unwrap();
        output_review::live::pick_live(owner, runtime, label, request, |root| {
            assert_eq!(label, "main");
            assert_eq!(
                root.canonicalize().unwrap(),
                project.canonicalize().unwrap()
            );
            Ok((!cancel).then(|| selected.clone()))
        })
    };
    assert!(invoke("detached", false).is_err());
    assert!(invoke("main", true).unwrap().is_null());
    let example = invoke("main", false).unwrap();
    assert_eq!(example["text"], CONTENT);
    assert_eq!(example["added"]["bytes"], CONTENT.len());
    assert_eq!(example["added"]["turn"], 2);
    assert_eq!(example["relative"], "approved-later-qa.md");
    assert_eq!(example["review"], view["review"]);
    assert_eq!(example["added"]["release"].as_str().unwrap().len(), 64);
    example
}

pub(super) fn assert_private(owner: &OrchestrationService, view: &Value, preview: &Value) {
    let store = owner.store_guard().unwrap();
    let data: String = store
        .conn
        .query_row(
            "SELECT group_concat(body) FROM (
        SELECT result AS body FROM audit_log UNION ALL SELECT projection_json FROM events
        UNION ALL SELECT value_json FROM settings)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let answer = view.to_string();
    for term in [
        CONTENT,
        "approved-later-qa",
        preview["digest"].as_str().unwrap(),
    ] {
        assert!(!answer.contains(term) && !data.contains(term));
    }
    assert!(!data.contains(preview["added"]["release"].as_str().unwrap()));
}
