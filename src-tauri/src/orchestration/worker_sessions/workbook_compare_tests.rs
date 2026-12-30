//! Exercise real checked-in public SpreadsheetML, strict owner commands,
//! in-process Worker authentication and the durable one-use operation.
use super::*;
use sha2::{Digest, Sha256};

fn body(book: &Local, cmd: Value) -> Value {
    let mut request = book.body(cmd);
    request["purpose"] = json!("differences");
    request
}
fn call(book: &Local, cmd: Value) -> Result<Value> {
    book.run(body(book, cmd), || {
        panic!("only an owner choice may open the picker")
    })
}
fn choose(book: &Local) -> Result<Value> {
    book.run(body(book, json!({"type":"choose"})), || {
        Ok(Some(book.file.clone()))
    })
}
fn review(
    book: &Local,
    picked: &Value,
    baseline: u32,
    candidate: u32,
    range: &str,
) -> Result<Value> {
    call(
        book,
        json!({"type":"compare","review":picked["review"],"baseline":baseline,"candidate":candidate,"range":range}),
    )
}
fn preview(book: &Local) -> Value {
    review(book, &choose(book).unwrap(), 1, 2, "A1:B4").unwrap()
}
fn consent(view: &Value) -> Value {
    let rows = view["differences"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(n, item)| {
            json!([
                item["address"],
                view["before"][n]["kind"],
                view["before"][n]["value"],
                view["after"][n]["kind"],
                view["after"][n]["value"],
                item["change"]
            ])
        })
        .collect::<Vec<_>>();
    let file = &view["file"];
    let payload = json!([
        "public-workbook-differences-v1",
        [
            view["generation"],
            view["runId"],
            view["taskId"],
            view["dispatchId"],
            view["agentId"],
            view["subscriptionId"],
            view["context"],
            view["review"],
            view["proposal"],
            view["expiresAtMs"]
        ],
        [file["name"], file["digest"], file["bytes"]],
        [view["baseline"]["index"], view["baseline"]["name"]],
        [view["candidate"]["index"], view["candidate"]["name"]],
        view["range"],
        rows
    ]);
    json!({"type":"startComparison","review":view["review"],"proposal":view["proposal"],
        "projectionDigest":hex::encode(Sha256::digest(payload.to_string().as_bytes())),
        "confirmed":true,"acknowledgeBaseline":true,"acknowledgeCandidate":true,"acknowledgeDifferences":true})
}
fn rows(book: &Local) -> Value {
    call(book, json!({"type":"history"})).unwrap()["items"].clone()
}
fn claim(book: &Local, id: &str) -> OrchestrationResponse {
    book.f
        .invoke(json!({"action":CELL_DIFFERENCES,"operationId":id}))
}
fn status(book: &Local, id: &str) -> OrchestrationResponse {
    book.f
        .invoke(json!({"action":"session.get","operationId":id}))
}
fn redacted(v: &Value) {
    private(v);
    let raw = v.to_string();
    for hidden in [
        "Totals",
        "Product",
        "Monitor",
        "A1:B4",
        "\"change\"",
        "\"before\"",
        "\"after\"",
        "\"baseline\"",
        "\"candidate\"",
    ] {
        assert!(
            !raw.contains(hidden),
            "comparison metadata contains original data"
        );
    }
}

async fn ready(book: &Local) -> (Value, String) {
    let view = preview(book);
    let opened = call(book, consent(&view)).unwrap();
    assert_eq!(opened["purpose"], "differences");
    assert_eq!(opened["subscriptionId"], book.sub);
    assert_eq!(opened["proposal"], view["proposal"]);
    assert!(opened["expiresAtMs"].as_i64().unwrap() <= view["expiresAtMs"].as_i64().unwrap());
    redacted(&opened);
    let id = opened["operationId"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let list = rows(book);
            redacted(&list);
            assert_eq!(list[0]["operationId"], id);
            if list[0]["state"] == "ready" {
                break;
            }
            assert_eq!(list[0]["state"], "reading");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    (view, id)
}

fn expected() -> Value {
    json!([
        {"address":"A1","change":"valueChanged"},{"address":"B1","change":"valueChanged"},
        {"address":"A2","change":"valueChanged"},{"address":"B2","change":"typeChanged"},
        {"address":"A3","change":"removed"},{"address":"B3","change":"removed"},
        {"address":"A4","change":"same"},{"address":"B4","change":"same"}
    ])
}

#[tokio::test]
async fn r916_workbook_comparison_is_an_explicit_independent_main_only_permission() {
    let book = Local::new(CELL_DIFFERENCES);
    assert!(single_plan("Codex", &[CELL_DIFFERENCES.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[CELL_DIFFERENCES.into()]).is_err());
    for role in [
        CELLS,
        "viewer.read_xlsx",
        "viewer.read_docx",
        NOTE_READ,
        "worktree:write",
        "model.request",
        "session.list",
    ] {
        assert!(single_plan("Codex", &[CELL_DIFFERENCES.into(), role.into()]).is_err());
    }
    let settings = book.f.owner.subscribe("main").unwrap().settings;
    assert_eq!(settings["workbookDifferences"], true);
    assert_eq!(settings["publicWorkbook"], true);
    assert_ne!(
        book.f.owner.subscribe("other").unwrap().settings["workbookDifferences"],
        true
    );
    let target: String = book
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
            [book.f.dispatch()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        target,
        json!(["local:workspace", "local:public-workbook-differences"]).to_string()
    );
    let single = Local::new(CELLS);
    assert!(choose(&single).is_err());
    assert!(call(&single, json!({"type":"history"})).is_err());
    let group = Local::new(CELL_DIFFERENCES);
    assert!(group.choose().is_err());
    assert!(
        !group
            .f
            .invoke(json!({"action":CELL_DIFFERENCES,"path":"elsewhere","range":"A1:B2"}))
            .ok
    );
    let derived = Local::new(NOTE_READ);
    assert!(choose(&derived).is_err());
}

#[tokio::test]
async fn r916_comparison_only_accepts_two_current_visible_sheet_numbers_and_one_canonical_rectangle()
 {
    let mut book = Local::new(CELL_DIFFERENCES);
    for (left, right, range) in [
        (1, 1, "A1"),
        (2, 2, "B2"),
        (0, 1, "A1"),
        (1, 3, "A1"),
        (3, 2, "A1"),
        (1, 2, "A1:C2"),
        (2, 1, "C2"),
        (1, 2, "A1:B9"),
        (1, 2, "A1:I1"),
        (1, 2, "A3:B3"),
        (1, 2, "a1"),
        (1, 2, "A1:A1"),
        (1, 2, "B2:A1"),
        (1, 2, "XFE1"),
        (1, 2, "B0"),
        (1, 2, "Totals!A1"),
        (1, 2, "A1,B1"),
    ] {
        let file = choose(&book).unwrap();
        assert_eq!(file["file"]["sheets"].as_array().unwrap().len(), 2);
        assert!(!file.to_string().contains("Internal"));
        assert!(review(&book, &file, left, right, range).is_err(), "{range}");
        assert!(review(&book, &file, 1, 2, "A1").is_err());
        book.context = fresh();
    }
    for purpose in [
        json!(null),
        json!("cells"),
        json!("Differences"),
        json!({"differences":null}),
        json!(true),
    ] {
        let mut req = body(&book, json!({"type":"choose"}));
        req["purpose"] = purpose;
        assert!(serde_json::from_value::<workbook::Request>(req).is_err());
    }
    for key in [
        "path",
        "source",
        "bytes",
        "otherFile",
        "range2",
        "otherRange",
        "alias",
        "output",
        "requestId",
        "all",
    ] {
        let mut cmd =
            json!({"type":"compare","review":fresh(),"baseline":1,"candidate":2,"range":"A1"});
        cmd[key] = json!("unexpected");
        assert!(serde_json::from_value::<workbook::Request>(body(&book, cmd)).is_err());
    }
    assert_eq!(rows(&book), json!([]));
}

#[tokio::test]
async fn r916_owner_sees_both_ordered_typed_grids_and_whole_projection_including_blanks_and_direction()
 {
    let mut book = Local::new(CELL_DIFFERENCES);
    let view = preview(&book);
    assert_eq!(view["status"], "comparison");
    assert_eq!(view["purpose"], "differences");
    assert_eq!(view["file"]["digest"], HASH);
    assert_eq!(view["baseline"], json!({"index":1,"name":"Totals"}));
    assert_eq!(view["candidate"], json!({"index":2,"name":"Inventory"}));
    assert_eq!(view["before"][2]["value"], "Keyboard");
    assert_eq!(view["after"][2]["value"], "上海");
    assert_eq!(view["before"][3]["kind"], "number");
    assert_eq!(view["after"][3]["kind"], "boolean");
    assert_eq!(view["before"][7]["kind"], "blank");
    assert_eq!(view["differences"], expected());
    let check = call(
        &book,
        json!({"type":"check","review":view["review"],"proposal":view["proposal"]}),
    )
    .unwrap();
    assert_eq!(check["status"], "current");
    assert_eq!(check["expiresAtMs"], view["expiresAtMs"]);
    assert!(check.get("before").is_none());
    let cancel = json!({"type":"dismiss","review":view["review"]});
    let dismissed = call(&book, cancel).unwrap();
    assert_eq!(dismissed["review"], view["review"]);
    assert!(call(&book, consent(&view)).is_err());
    book.context = fresh();
    let back = review(&book, &choose(&book).unwrap(), 2, 1, "A1:B4").unwrap();
    assert_eq!(back["before"], view["after"]);
    assert_eq!(back["after"], view["before"]);
    assert_eq!(back["differences"][4]["change"], "added");
    assert_eq!(back["differences"][5]["change"], "added");
    assert_eq!(back["differences"][6]["change"], "same");
}

#[tokio::test]
async fn r916_comparison_denies_reordered_substituted_or_partially_acknowledged_disclosures() {
    let mut book = Local::new(CELL_DIFFERENCES);
    for issue in 0usize..16 {
        let v = preview(&book);
        let mut shown = v.clone();
        match issue {
            0 => shown["before"][0]["value"] = json!("changed"),
            1 => shown["after"][6]["kind"] = json!("text"),
            2 => shown["candidate"]["name"] = json!("other"),
            3 => shown["baseline"]["index"] = json!(2),
            4 => shown["differences"].as_array_mut().unwrap().reverse(),
            5 => shown["differences"][7]["change"] = json!("removed"),
            6 => shown["expiresAtMs"] = json!(now_ms() + 120000),
            7 => shown["file"]["digest"] = json!("f".repeat(64)),
            8 => shown["taskId"] = json!("other"),
            9 => shown["dispatchId"] = json!("another"),
            10 => shown["subscriptionId"] = json!("other"),
            11 => shown["range"] = json!("B1"),
            _ => (),
        }
        let mut cmd = consent(&shown);
        if issue >= 12 {
            cmd[[
                "confirmed",
                "acknowledgeBaseline",
                "acknowledgeCandidate",
                "acknowledgeDifferences",
            ][issue - 12]] = json!(false);
        }
        assert!(call(&book, cmd).is_err(), "{issue}");
        assert!(call(&book, consent(&v)).is_err());
        book.context = fresh();
    }
    assert_eq!(rows(&book), json!([]));
}

#[tokio::test]
async fn r916_comparison_rejects_single_range_actions_and_never_releases_a_cell_value_or_label() {
    let book = Local::new(CELL_DIFFERENCES);
    let (view, id) = ready(&book).await;
    assert!(!book.read(&id).ok);
    assert!(
        book.call(json!({"type":"cancel","operationId":id}))
            .is_err()
    );
    assert_eq!(book.rows(), json!([]));
    let list = book
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    assert_eq!(list["items"][0]["action"], CELL_DIFFERENCES);
    assert_eq!(status(&book, &id).result.unwrap(), list["items"][0]);
    redacted(&list);
    for params in [
        json!({"action":CELL_DIFFERENCES,"operationId":id,"difference":"A1"}),
        json!({"action":"session.get","operationId":id,"view":"differences"}),
        json!({"action":CELL_DIFFERENCES,"operationId":id,"values":true}),
        json!({"action":CELL_DIFFERENCES,"operationId":view["proposal"]}),
    ] {
        assert!(!book.f.invoke(params).ok);
    }
    let reply = claim(&book, &id).result.unwrap();
    assert_eq!(
        reply,
        json!({"operationId":id,"action":CELL_DIFFERENCES,"range":"A1:B4","differences":expected()})
    );
    private(&reply);
    assert!(!claim(&book, &id).ok);
    assert!(!status(&book, &id).ok);
    assert_eq!(rows(&book)[0]["state"], "consumed");
    assert!(call(&book, consent(&view)).is_err());
    let s = book.f.owner.store_guard().unwrap();
    let (policy,result,digest):(String,String,String)=s.conn.query_row(
        "SELECT a.policy,a.result,r.target_digest FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
         WHERE r.operation_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(policy, "worker.workbook.differences.v1");
    assert_eq!(result, "consumed");
    assert_eq!(digest.len(), 64);
    assert_ne!(digest, HASH);
    assert_ne!(digest, consent(&view)["projectionDigest"].as_str().unwrap());
    redacted(&serde_json::to_value(s.events_since("g", 0, 500).unwrap()).unwrap());
}

#[tokio::test]
async fn r916_comparison_rejects_hidden_geometry_sensitive_fragments_and_unavailable_second_sheet()
{
    let mut book = Local::new(CELL_DIFFERENCES);
    for (part, old, new) in [
        (
            "xl/worksheets/sheet1.xml",
            "<sheetData>",
            "<cols><col min=\"1\" max=\"1\" width=\"10\"/><col min=\"2\" max=\"2\" width=\"10\" hidden=\"1\"/></cols><sheetData>",
        ),
        (
            "xl/worksheets/sheet2.xml",
            "<row r=\"2\"",
            "<row hidden=\"1\" r=\"2\"",
        ),
        (
            "xl/worksheets/sheet2.xml",
            "<sheetData>",
            "<cols><col min=\"2\" max=\"2\" hidden=\"true\"/></cols><sheetData>",
        ),
        ("xl/sharedStrings.xml", "<t>Region</t>", "<t>secret</t>"),
        // Adjacent values in the paired display join right A1 and left B1.
        (
            "xl/sharedStrings.xml",
            "<t>Q4</t></si><si><t>Q5</t></si><si><t>Keyboard</t></si><si><t>Monitor</t></si><si><t>Next page</t></si><si><t>Beyond L</t></si><si><t>Region</t>",
            "<t>key</t></si><si><t>Q5</t></si><si><t>Keyboard</t></si><si><t>Monitor</t></si><si><t>Next page</t></si><si><t>Beyond L</t></si><si><t>Api</t>",
        ),
        (
            "xl/sharedStrings.xml",
            "<t>Product</t>",
            "<t>person@example.invalid</t>",
        ),
        ("xl/sharedStrings.xml", "<t>上海</t>", "<t>../private</t>"),
        (
            "xl/sharedStrings.xml",
            "<si><t>Product</t></si>",
            "<si><t>api</t></si>",
        ),
    ] {
        let bytes = if new.contains(">api<") {
            // Neither cell contains the complete protected label.
            mutate(
                "xl/sharedStrings.xml",
                "<si><t>Product</t></si><si><t>Q4</t></si><si><t>Q5</t></si><si><t>Keyboard</t></si><si><t>Monitor</t></si><si><t>Next page</t></si><si><t>Beyond L</t></si><si><t>Region</t></si>",
                "<si><t>api</t></si><si><t>Q4</t></si><si><t>Q5</t></si><si><t>Keyboard</t></si><si><t>Monitor</t></si><si><t>Next page</t></si><si><t>Beyond L</t></si><si><t>key</t></si>",
            )
        } else {
            mutate(part, old, new)
        };
        sample(&book.file, &bytes);
        let picked = choose(&book).unwrap();
        assert!(review(&book, &picked, 1, 2, "A1:B2").is_err(), "{new}");
        book.context = fresh();
    }
    sample(
        &book.file,
        &mutate(
            "xl/workbook.xml",
            "name=\"Inventory\"",
            "name=\"Inventory\" state=\"hidden\"",
        ),
    );
    assert!(choose(&book).is_err());
    assert_eq!(rows(&book), json!([]));
}

#[path = "workbook_compare_hosted.rs"]
mod hosted;
#[path = "workbook_compare_lifecycle.rs"]
mod lifecycle;
