//! Authorized disposable Linux environments only. The expected manifest
//! must be supplied independently and must contain only counts.
use super::*;
use crate::nettools::LIMIT;

#[test]
#[ignore = "Opt-in isolated Linux fixtures with an independently approved aggregate only"]
fn orchestration_native_interface_summary_matches_isolated_counts_without_opening_sockets() {
    let expected: Value =
        serde_json::from_str(&std::env::var("TAOMNI_QA_INTERFACE_COUNTS").unwrap()).unwrap();
    let keys = [
        "enabled",
        "disabled",
        "up",
        "down",
        "lowerLayerDown",
        "dormant",
        "testing",
        "notPresent",
        "unknown",
    ];
    assert_eq!(expected.as_object().unwrap().len(), keys.len());
    assert!(
        keys.iter()
            .all(|&k| expected[k].as_u64().is_some_and(|x| x < LIMIT as u64))
    );
    assert_eq!(
        keys[2..]
            .iter()
            .map(|&k| expected[k].as_u64().unwrap())
            .sum::<u64>(),
        expected["enabled"].as_u64().unwrap()
    );
    assert!(
        expected["disabled"].as_u64().unwrap() + expected["enabled"].as_u64().unwrap()
            < LIMIT as u64
    );
    let (_tmp, owner, sub, _) = setup();
    let run = |cmd| owner.execute(&actor(), request(&sub, cmd));
    let review = run(json!({"type":"review"})).result.unwrap();
    assert!(review.get("counts").is_none());
    let id = &review["review"];
    let confirm =
        json!({"type":"summarize","review":id,"confirmed":true,"compareWhileVisible":true});
    let result = run(confirm.clone()).result.unwrap();
    assert_eq!(result.as_object().unwrap().len(), 6);
    assert!(result["counts"] == expected);
    assert!(!run(confirm).ok);
    std::thread::sleep(Duration::from_millis(3100));
    let status = run(json!({"type":"check","review":id})).result.unwrap();
    assert_eq!(status["current"], true);
    assert!(status.get("counts").is_none());
    let cancel = run(json!({"type":"cancel","review":id}));
    assert_eq!(cancel.result.unwrap()["cancelled"], true);
    assert!(!run(json!({"type":"check","review":id})).ok);
}
