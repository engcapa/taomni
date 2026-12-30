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

#[cfg(not(target_os = "linux"))]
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
        FIRST_TEXT,
        SECOND_TEXT,
        SECOND_FILE,
    ] {
        assert!(!answer.contains(term) && !data.contains(term));
    }
    for entry in preview["entries"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(preview))
    {
        let digest = entry["digest"].as_str().unwrap();
        assert!(!data.contains(digest) && !answer.contains(digest));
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
    if epoch == 5 {
        let preview = selection.as_ref().unwrap();
        let entries=preview["entries"].as_array().unwrap().iter().map(|entry| json!({
            "ordinal":entry["ordinal"],"bytes":entry["bytes"],"digest":entry["digest"],"confirmed":true
        })).collect::<Vec<_>>();
        action["type"] = json!("followTurnWorkspace");
        action["approval"] = json!({"kind":"workspace","known":materials,"confirmed":true,
            "added":preview["added"],"entries":entries});
        let mut wrong = action.clone();
        wrong["type"] = json!("followTurnFile");
        assert!(review("main", wrong).is_err());
        let mut wrong = action.clone();
        wrong["approval"]["entries"][1]["digest"] = json!("0".repeat(64));
        assert!(review("main", wrong).is_err());
        materials.push(preview["added"].clone());
    } else if let Some(file) = &selection {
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
    if epoch == 4 || epoch == 6 {
        action["type"] = json!(if epoch == 6 {
            "followTurnWorkspace"
        } else {
            "followTurnFile"
        });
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

const FIRST_TEXT: &str = "Revised excerpt 第五轮";
const SECOND_TEXT: &str = "New pair of headings";
const SECOND_FILE: &str = "public-group-qa.md";

pub(super) fn workspace(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    project: &Path,
    view: &Value,
) -> Value {
    let first = project.join("review-only-qa.txt");
    let second = project.join(SECOND_FILE);
    std::fs::write(&first, FIRST_TEXT).unwrap();
    std::fs::write(&second, SECOND_TEXT).unwrap();
    let choose = |label: &str, cancel: bool| {
        let request=serde_json::from_value(json!({
            "generation":view["generation"],"runId":view["runId"],"taskId":view["taskId"],
            "dispatchId":view["dispatchId"],"peerRef":view["peerRef"],"revision":view["revision"],
            "action":{"type":"pickTurnWorkspace","review":view["review"],"known":view["conversation"]["documents"]}
        })).unwrap();
        output_review::live::pick_workspace_live(owner, runtime, label, request, |root| {
            assert_eq!(label, "main");
            assert_eq!(
                root.canonicalize().unwrap(),
                project.canonicalize().unwrap()
            );
            Ok((!cancel).then(|| vec![first.clone(), second.clone()]))
        })
    };
    assert!(choose("detached", false).is_err());
    assert!(choose("main", true).unwrap().is_null());
    let preview = choose("main", false).unwrap();
    assert_eq!(preview["added"]["turn"], 5);
    assert_eq!(preview["added"]["files"], 2);
    assert_eq!(preview["entries"][0]["text"], FIRST_TEXT);
    assert_eq!(preview["entries"][1]["text"], SECOND_TEXT);
    preview
}

pub(super) fn retire(project: &Path) {
    std::fs::remove_file(project.join(SECOND_FILE)).unwrap();
    std::fs::remove_file(project.join("review-only-qa.txt")).unwrap();
}
