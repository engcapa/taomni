//! Hosted only. Exercise real managed actor and NTFS or macOS project files.
//! These callbacks test selection processing. The native OS picker and host
//! window interaction still require their own matching QA evidence.
use super::*;
use std::path::Path;

const CONTENT: &str = "Fresh public excerpt 第二轮";
const NEXT: &str = "New independent excerpt 第三轮";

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
    let later = view["conversation"]["turn"] == 2;
    let content = if later { NEXT } else { CONTENT };
    std::fs::write(&selected, content).unwrap();
    let action = if later {
        json!({"type":"pickFollowingFile","review":view["review"],"known":[view["conversation"]["added"]]})
    } else {
        json!({"type":"pickTurnFile","review":view["review"]})
    };
    let invoke = |label: &str, cancel: bool| {
        let request = serde_json::from_value(json!({
            "generation":view["generation"],"runId":view["runId"],"taskId":view["taskId"],
            "dispatchId":view["dispatchId"],"peerRef":view["peerRef"],"revision":view["revision"],
            "action":action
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
    assert_eq!(example["text"], content);
    assert_eq!(example["added"]["bytes"], content.len());
    assert_eq!(example["added"]["turn"], if later { 3 } else { 2 });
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
        NEXT,
        "approved-later-qa",
        preview["digest"].as_str().unwrap(),
    ] {
        assert!(!answer.contains(term) && !data.contains(term));
    }
    assert!(!data.contains(preview["added"]["release"].as_str().unwrap()));
}

/// Check each personal decision before and after the scheduler wake.
/// The same call must not enqueue another turn or expose an old answer.
pub(super) fn submit<E: std::fmt::Debug>(
    owner: &OrchestrationService,
    review: &impl Fn(&str, Value) -> std::result::Result<Value, E>,
    mut action: Value,
    epoch: i64,
    selection: &Option<Value>,
    materials: &mut Vec<Value>,
) -> Value {
    if let Some(file) = &selection {
        action["type"] = json!("followTurnFile");
        action["approval"] = json!({"kind":"add","confirmed":true,
                    "added":file["added"],"digest":file["digest"]});
        if !materials.is_empty() {
            assert!(review("main", action.clone()).is_err());
            action["approval"]["kind"] = json!("extend");
            action["approval"]["known"] = json!(materials);
            let mut stale = action.clone();
            stale["approval"]["known"][0]["release"] = json!("0".repeat(64));
            assert!(review("main", stale).is_err());
        }
        materials.push(file["added"].clone());
        let mut wrong = action.clone();
        wrong["approval"]["confirmed"] = json!(false);
        assert!(review("main", wrong).is_err());
        let mut wrong = action.clone();
        wrong["approval"]["digest"] = json!("c".repeat(64));
        assert!(review("main", wrong).is_err());
    }
    if epoch == 4 {
        action["type"] = json!("followTurnFile");
        action["approval"] = json!({"kind":"reuseAll","known":materials,"confirmed":true});
        let mut swapped = action.clone();
        swapped["approval"]["known"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(review("main", swapped).is_err());
    }
    assert!(review("detached", action.clone()).is_err());
    let queued = review("main", action.clone()).unwrap();
    assert_eq!(queued["status"], "followQueued");
    assert_eq!(queued["turn"], epoch);
    if action.get("original").is_some() {
        assert_eq!(queued["original"], action["original"]);
    }
    if let Some(file) = &selection {
        if epoch == 2 {
            assert_eq!(queued["added"], file["added"]);
        }
        assert_private(owner, &queued, file);
    }
    if epoch > 2 {
        assert!(queued.get("added").is_none());
        assert_eq!(queued["documents"], json!(materials));
    }
    assert!(!queued.to_string().contains("Now compare"));
    assert!(review("main", action.clone()).is_err());
    assert!(review("main", json!({"type":"readText"})).is_err());
    action
}
