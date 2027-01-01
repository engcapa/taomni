//! Hosted only. Exercise real managed actor and project files on each supported OS.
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
    trial(&pin.name, true, false, Some(true), true, true, None).await;
}

#[tokio::test]
#[ignore = "Requires the original reviewed snapshot and a later inline transfer on the same actor"]
async fn orchestration_native_offline_turn_file_keeps_the_original_snapshot_unchanged() {
    let pin = Pin::configured().unwrap();
    assert!(pin.workspace_snapshot());
    for batch in [
        None,
        Some(Batch::Tables),
        Some(Batch::Records),
        Some(Batch::Tsv),
        Some(Batch::Jsonl),
        Some(Batch::Ndjson),
    ] {
        trial(&pin.name, true, false, Some(true), true, true, batch).await;
    }
}

#[tokio::test]
#[ignore = "Hosted only. Requires paired offline workspace, exact CSV approvals and physical teardown"]
async fn orchestration_native_offline_csv_dialects_keep_independent_history() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let pin = Pin::configured().unwrap();
    assert!(pin.workspace_snapshot());
    for (order, receipt) in [
        (
            csv::Order::QuotedFirst,
            "Offline ACP confirmed quoted CSV before plain CSV with fresh approvals and exact bytes for both groups.",
        ),
        (
            csv::Order::PlainFirst,
            "Offline ACP confirmed plain CSV before quoted CSV with fresh approvals and exact bytes for both groups.",
        ),
    ] {
        trial(
            &pin.name,
            true,
            false,
            Some(true),
            true,
            true,
            Some(Batch::CsvPair(order)),
        )
        .await;
        println!("{receipt}");
    }
}

// Send a valid context-only request to reach the history check. Reusing
// the richer action would leave format decisions forbidden by serde.
pub(super) fn context_only(view: &Value, text: &Value) -> Value {
    json!({"type":"followContext","text":text,"confirmed":true,"useOriginal":true,
        "original":view["conversation"]["original"],"review":view["review"]})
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
        SOURCE_ONE,
        SOURCE_TWO,
        SOURCE_BODY,
        HEADER_BODY,
        TABLE_ONE,
        TABLE_TWO,
        "quoted-1-qa.csv",
        "quoted-2-qa.csv",
        "plain-1-qa.csv",
        "plain-2-qa.csv",
        "-91.00400",
        "-81.00400",
        "0.92400",
        "0.82400",
        RECORD_ONE,
        RECORD_TWO,
        "first-stream-qa",
        "next-stream-qa",
        "first-series-qa",
        "next-series-qa",
        "first-grid-qa",
        "next-grid-qa",
        "-53.0010",
        "0.542",
        "-63.0010",
        "0.642",
        "-73.0010",
        "0.742",
        "-17.0050",
        "12.625",
        "sample,value,ok",
        "count,ratio",
    ] {
        assert!(!answer.contains(term) && !data.contains(term));
    }
    for entry in preview["entries"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(preview))
    {
        let quoted = entry["text"].to_string();
        for term in [
            entry["digest"].as_str().unwrap(),
            entry["relative"].as_str().unwrap(),
            quoted.as_str(),
        ] {
            assert!(!data.contains(term) && !answer.contains(term));
        }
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
    if matches!(epoch, 5 | 7) {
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
    if matches!(epoch, 4 | 6 | 8) {
        action["type"] = json!(if epoch >= 6 {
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
    if epoch >= 7 {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnSources");
        action["reviewedSources"] = json!(false);
        assert!(review("main", action.clone()).is_err());
        action["reviewedSources"] = json!(true);
    }
    if materials.iter().any(|entry| entry.get("tables").is_some()) {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnTables");
        action["reviewedSources"] = json!(epoch < 7);
        action["reviewedTables"] = json!(true);
        assert!(review("main", action.clone()).is_err());
        action["reviewedSources"] = json!(epoch >= 7);
        let mut refused = action.clone();
        refused["reviewedTables"] = json!(false);
        assert!(review("main", refused).is_err());
    }
    if materials.iter().any(|entry| entry.get("tsv").is_some()) {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnTsv");
        action["reviewedSources"] = json!(epoch >= 7);
        action["reviewedTables"] = json!(false);
        action["reviewedRecords"] = json!(false);
        action["reviewedTsv"] = json!(true);
        for field in [
            "reviewedSources",
            "reviewedTables",
            "reviewedRecords",
            "reviewedTsv",
        ] {
            let mut mismatch = action.clone();
            mismatch[field] = json!(!action[field].as_bool().unwrap());
            assert!(review("main", mismatch).is_err());
        }
    }
    if materials.iter().any(|entry| entry.get("jsonl").is_some()) {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnJsonl");
        action["reviewedSources"] = json!(epoch >= 7);
        action["reviewedTables"] = json!(false);
        action["reviewedRecords"] = json!(false);
        action["reviewedTsv"] = json!(false);
        action["reviewedJsonl"] = json!(true);
        for field in [
            "reviewedSources",
            "reviewedTables",
            "reviewedRecords",
            "reviewedJsonl",
            "reviewedTsv",
        ] {
            let mut mismatch = action.clone();
            mismatch[field] = json!(!action[field].as_bool().unwrap());
            assert!(review("main", mismatch).is_err());
        }
    }
    if materials.iter().any(|entry| entry.get("ndjson").is_some()) {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnNdjson");
        action["reviewedSources"] = json!(epoch >= 7);
        action["reviewedTables"] = json!(false);
        action["reviewedRecords"] = json!(false);
        action["reviewedTsv"] = json!(false);
        action["reviewedJsonl"] = json!(false);
        action["reviewedNdjson"] = json!(true);
        let mut legacy = action.clone();
        legacy["type"] = json!("followTurnJsonl");
        legacy["reviewedJsonl"] = json!(true);
        legacy.as_object_mut().unwrap().remove("reviewedNdjson");
        assert!(review("main", legacy).is_err());
        for field in [
            "reviewedSources",
            "reviewedTables",
            "reviewedRecords",
            "reviewedJsonl",
            "reviewedNdjson",
            "reviewedTsv",
        ] {
            let mut mismatch = action.clone();
            mismatch[field] = json!(!action[field].as_bool().unwrap());
            assert!(review("main", mismatch).is_err());
        }
    }
    if materials.iter().any(|entry| entry.get("records").is_some()) {
        assert!(review("main", action.clone()).is_err());
        action["type"] = json!("followTurnRecords");
        action["reviewedSources"] = json!(epoch >= 7);
        action["reviewedTables"] = json!(false);
        action["reviewedRecords"] = json!(true);
        for field in ["reviewedSources", "reviewedTables", "reviewedRecords"] {
            let mut mismatch = action.clone();
            mismatch[field] = json!(!action[field].as_bool().unwrap());
            assert!(review("main", mismatch).is_err());
        }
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

const SOURCE_ONE: &str = "private-name-qa.rs";
const SOURCE_TWO: &str = "other-name-qa.h";
const SOURCE_BODY: &str = "pub const SIZE: u32 = 23;";
const HEADER_BODY: &str = "#define SIZE 23";

const TABLE_ONE: &str = "first-metric-qa.csv";
const TABLE_TWO: &str = "next-metric-qa.csv";

const RECORD_ONE: &str = "first-record-qa.json";
const RECORD_TWO: &str = "next-record-qa.json";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Batch {
    CsvPair(csv::Order),
    Tsv,
    Jsonl,
    Ndjson,
    Tables,
    Records,
}

pub(super) fn samples(sources: bool, batch: Option<Batch>) -> [(&'static str, &'static str); 2] {
    assert!(!sources || batch.is_none());
    if batch == Some(Batch::Ndjson) {
        [
            (
                "first-series-qa.ndjson",
                "{\"x\":-53.0010,\"ok\":true}\r\n{\"x\":2,\"ok\":false}\r\n",
            ),
            ("next-series-qa.ndjson", "{\"ratio\":0.542,\"count\":5}\n"),
        ]
    } else if batch == Some(Batch::Jsonl) {
        [
            (
                "first-stream-qa.jsonl",
                "{\"x\":-63.0010,\"ok\":true}\r\n{\"x\":2,\"ok\":false}\r\n",
            ),
            ("next-stream-qa.jsonl", "{\"ratio\":0.642,\"count\":5}"),
        ]
    } else if batch == Some(Batch::Tsv) {
        [
            ("first-grid-qa.tsv", "x\tvalid\r\n-73.0010\ttrue\r\n"),
            ("next-grid-qa.tsv", "count\tratio\n5\t0.742"),
        ]
    } else if batch == Some(Batch::Records) {
        [
            (RECORD_ONE, r#"[{"x":-17.0050,"ok":true}]"#),
            (RECORD_TWO, r#"[{"ratio":12.625,"valid":false}]"#),
        ]
    } else if batch == Some(Batch::Tables) {
        [
            (TABLE_ONE, "sample,value,ok\n1,-3,true"),
            (TABLE_TWO, "count,ratio\n5,0.4"),
        ]
    } else if sources {
        [(SOURCE_ONE, SOURCE_BODY), (SOURCE_TWO, HEADER_BODY)]
    } else {
        [
            ("review-only-qa.txt", FIRST_TEXT),
            (SECOND_FILE, SECOND_TEXT),
        ]
    }
}

pub(super) fn workspace(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    project: &Path,
    view: &Value,
    sources: bool,
    batch: Option<Batch>,
) -> Value {
    let [(name1, body1), (name2, body2)] = samples(sources, batch);
    let first = project.join(name1);
    let second = project.join(name2);
    std::fs::write(&first, body1).unwrap();
    std::fs::write(&second, body2).unwrap();
    let action = if batch == Some(Batch::Ndjson) {
        "pickTurnNdjson"
    } else if batch == Some(Batch::Jsonl) {
        "pickTurnJsonl"
    } else if batch == Some(Batch::Tsv) {
        "pickTurnTsv"
    } else if batch == Some(Batch::Records) {
        "pickTurnRecords"
    } else if batch == Some(Batch::Tables) {
        "pickTurnTables"
    } else if sources {
        "pickTurnSources"
    } else {
        "pickTurnWorkspace"
    };
    let choose = |label: &str, cancel: bool| {
        let request=serde_json::from_value(json!({
            "generation":view["generation"],"runId":view["runId"],"taskId":view["taskId"],
            "dispatchId":view["dispatchId"],"peerRef":view["peerRef"],"revision":view["revision"],
            "action":{"type":action,"review":view["review"],"known":view["conversation"]["documents"]}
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
    if batch == Some(Batch::Ndjson) {
        std::fs::write(&second, body2.strip_suffix('\n').unwrap()).unwrap();
        assert!(choose("main", false).is_err());
        std::fs::write(&second, body2).unwrap();
    }
    let preview = choose("main", false).unwrap();
    assert_eq!(preview["added"]["turn"], if sources { 7 } else { 5 });
    assert_eq!(
        preview["added"].get("tables").is_some(),
        batch == Some(Batch::Tables)
    );
    assert_eq!(
        preview["added"].get("records").is_some(),
        batch == Some(Batch::Records)
    );
    assert_eq!(
        preview["added"].get("tsv").is_some(),
        batch == Some(Batch::Tsv)
    );
    assert_eq!(
        preview["added"].get("jsonl").is_some(),
        batch == Some(Batch::Jsonl)
    );
    assert_eq!(
        preview["added"].get("ndjson").is_some(),
        batch == Some(Batch::Ndjson)
    );
    assert_eq!(preview["added"].get("sources").is_some(), sources);
    assert_eq!(preview["added"]["files"], 2);
    assert_eq!(preview["entries"][0]["text"], body1);
    assert_eq!(preview["entries"][1]["text"], body2);
    preview
}

pub(super) fn retire(project: &Path, sources: bool, batch: Option<Batch>) {
    for (name, _) in samples(sources, batch) {
        std::fs::remove_file(project.join(name)).unwrap();
    }
}

pub(super) fn reply(epoch: i64, batch: Option<Batch>) -> &'static str {
    match (epoch, batch) {
        (2, _) => "Only the new answer",
        (3, _) => "New version received",
        (4, _) => "Kept both versions",
        (5..=8, Some(Batch::CsvPair(order))) => order.reply(epoch),
        (5, Some(Batch::Jsonl)) => "Received approved JSON Lines files",
        (5, Some(Batch::Ndjson)) => "Received approved NDJSON files",
        (5, Some(Batch::Tsv)) => "Received approved TSV files",
        (5, Some(Batch::Tables)) => "Received both approved tables",
        (5, Some(Batch::Records)) => "Received approved JSON records",
        (5, None) => "Received the new group",
        (6, _) => "Kept every version",
        (7, _) => "Received the approved sources",
        (8, _) => "Retained the approved sources",
        _ => unreachable!(),
    }
}

pub(super) fn check_history(materials: &[Value], batch: Option<Batch>) {
    assert_eq!(materials.len(), 4);
    assert_eq!(materials[3]["sources"], true);
    assert_eq!(materials[3]["files"], 2);
    println!("Offline ACP received a reviewed source group once and stopped at eight turns.");
    assert_eq!(materials[2]["files"], 2);
    assert_eq!(
        materials[2].get("tables").is_some(),
        batch == Some(Batch::Tables)
    );
    assert_eq!(
        materials[2].get("records").is_some(),
        batch == Some(Batch::Records)
    );
    assert_eq!(materials[2].get("tsv").is_some(), batch == Some(Batch::Tsv));
    assert_eq!(
        materials[2].get("jsonl").is_some(),
        batch == Some(Batch::Jsonl)
    );
    assert_eq!(
        materials[2].get("ndjson").is_some(),
        batch == Some(Batch::Ndjson)
    );
    match batch {
        Some(Batch::CsvPair(_)) => unreachable!("CSV pairs keep their own history"),
        Some(Batch::Jsonl) => {
            assert_eq!(materials[2]["jsonl"], true);
            println!(
                "The original workspace actor received both JSON Lines files once and required independent JSON Lines and source consent."
            );
        }
        Some(Batch::Ndjson) => {
            assert_eq!(materials[2]["ndjson"], true);
            println!(
                "The original workspace actor received both NDJSON files once and required independent NDJSON and source consent."
            );
        }
        Some(Batch::Tsv) => {
            assert_eq!(materials[2]["tsv"], true);
            println!(
                "The original workspace actor received both TSV files once and required independent TSV and source consent."
            );
        }
        Some(Batch::Tables) => {
            assert_eq!(materials[2]["tables"], true);
            println!(
                "The original workspace actor received both tables once and required independent table and source consent."
            );
        }
        Some(Batch::Records) => {
            assert_eq!(materials[2]["records"], true);
            println!(
                "The original workspace actor received both JSON records once and required independent record and source consent."
            );
        }
        None => {}
    }
    println!(
        "Offline ACP received one separately approved workspace group and reused it without retransmission."
    );
}
