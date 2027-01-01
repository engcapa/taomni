//! Hosted Git integration on a disposable ordinary checkout. Keep it out
//! of all local unit filters, including the in-memory inventory tests.
use super::*;
use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse};

fn execute(service: &OrchestrationService, id: &str, params: Value) -> OrchestrationResponse {
    service.execute(
        &AuthenticatedPrincipal::desktop_human("main", now_ms()),
        OrchestrationRequest {
            command: COMMAND.into(),
            params,
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
        },
    )
}

pub(in crate::orchestration) fn capture(
    service: &OrchestrationService,
    repo: &Path,
    thread: &str,
    turn: &str,
    quota: usize,
) -> CapturedCheckpoint {
    let mut params = json!({"threadId":thread,"turnId":turn,"repoRoot":repo,"quota":quota});
    let first = execute(service, &Uuid::new_v4().to_string(), params.clone());
    assert!(first.ok, "{first:?}");
    let mut result = first.result.unwrap();
    if result["status"] == "quotaReview" {
        assert!(!result["candidates"].as_array().unwrap().is_empty());
        params["quotaReview"] = result["review"].clone();
        params["confirmed"] = json!(true);
        let id = Uuid::new_v4().to_string();
        let confirmed = execute(service, &id, params.clone());
        assert!(confirmed.ok, "{confirmed:?}");
        result = confirmed.result.unwrap();
        assert_eq!(
            execute(service, &id, params.clone()).result,
            Some(result.clone())
        );
        assert!(!execute(service, &Uuid::new_v4().to_string(), params).ok);
    }
    serde_json::from_value(result).unwrap()
}

#[test]
#[ignore = "Hosted local Git transaction and real quota protection"]
fn orchestration_native_managed_checkpoint_review_and_transaction() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().canonicalize().unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&repo, args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    let file = repo.join("file.txt");
    std::fs::write(&file, "base").unwrap();
    git(&["add", "file.txt"]);
    git(&[
        "-c",
        "user.name=QA",
        "-c",
        "user.email=qa@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    std::fs::write(&file, "first").unwrap();
    let service = OrchestrationService::open_in_memory("qa").unwrap();
    let first = capture(&service, &repo, "sample", "z-first", 2);
    std::fs::write(&file, "second").unwrap();
    let second = capture(&service, &repo, "sample", "a-second", 2);
    let input = json!({"repoRoot":repo,"threadId":"sample","turnId":"b-third","quota":2});
    let review = execute(&service, "review", input.clone()).result.unwrap();
    assert_eq!(review["candidates"][0]["refName"], first.ref_name);
    let mut confirm = input.clone();
    confirm["quotaReview"] = review["review"].clone();
    confirm["confirmed"] = json!(true);
    std::fs::write(&file, "changed").unwrap();
    assert!(!execute(&service, "late", confirm).ok);
    verify_tree(&repo, &first.ref_name, &first.tree_oid).unwrap();
    let fresh = capture(&service, &repo, "sample", "b-third", 2);
    assert_eq!(fresh.pruned_refs, vec![first.ref_name.clone()]);
    let history = |label: &str| {
        let reply = service.execute(
            &AuthenticatedPrincipal::desktop_human(label, now_ms()),
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                command: "events.since".into(),
                request_id: Uuid::new_v4().to_string(),
                params: json!({"generation":"qa","afterSeq":"0"}),
            },
        );
        assert!(reply.ok, "{reply:?}");
        reply.result.unwrap()["events"].as_array().unwrap().clone()
    };
    let main = history("main");
    let detached = history("detached-1");
    assert_eq!(main.len(), detached.len());
    let mut latest = 0;
    for (original, hidden) in main.iter().zip(&detached) {
        assert_eq!(original["seq"], hidden["seq"]);
        if original["eventType"] == "checkpoint.captured" {
            if original["projection"] == json!(fresh) {
                latest += 1;
            }
            assert_eq!(hidden["eventType"], "projection.invalidated");
            assert_eq!(hidden["entityId"], "");
            assert!(hidden["projection"].is_null());
        }
    }
    assert_eq!(latest, 1);
    let live = Repo::open(&repo).unwrap().inventory().unwrap();
    assert_eq!(live.len(), 2);
    assert!(!live.contains_key(&first.ref_name));
    assert_eq!(live[&second.ref_name], second.tree_oid);
    assert_eq!(live[&fresh.ref_name], fresh.tree_oid);
    assert_eq!(git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed");
    assert!(execute(&service, "late-replay", input).result.is_none());

    let other = name("sample", "unknown").unwrap();
    git(&["update-ref", &other, &second.tree_oid]);
    let protected = json!({"repoRoot":repo,"threadId":"sample","turnId":"fourth","quota":1});
    assert!(!execute(&service, "unknown", protected).ok);
    verify_tree(&repo, &other, &second.tree_oid).unwrap();
    let mut moved = json!({"repoRoot":repo,"threadId":"sample","turnId":"fourth","quota":3});
    let old = execute(&service, "swapping", moved.clone()).result.unwrap();
    assert_eq!(old["candidates"][0]["refName"], second.ref_name);
    moved["quotaReview"] = old["review"].clone();
    moved["confirmed"] = json!(true);
    git(&[
        "update-ref",
        &second.ref_name,
        &first.tree_oid,
        &second.tree_oid,
    ]);
    assert!(!execute(&service, "swapped", moved).ok);
    verify_tree(&repo, &second.ref_name, &first.tree_oid).unwrap();
    assert_eq!(
        git(&["rev-parse", "--verify", "HEAD^{tree}"]),
        git(&["write-tree"])
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "changed");
}
