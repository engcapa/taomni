//! Hosted workspace trials. The previous pair has been deleted before
//! every retention request. The second selection must never inherit the
//! first decision, even when the extension and process are the same.
use super::*;
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    QuotedFirst,
    PlainFirst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialect {
    Quoted,
    Plain,
}

impl Dialect {
    fn pair(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::Quoted => [
                (
                    "quoted-1-qa.csv",
                    "\"sample\",\"value\",\"ok\"\r\n\"1\",\"-91.00400\",\"true\"\r\n\"2\",\"7\",\"false\"\r\n",
                ),
                ("quoted-2-qa.csv", "\"count\",\"ratio\"\n\"5\",\"0.92400\""),
            ],
            Self::Plain => [
                (
                    "plain-1-qa.csv",
                    "sample,value,ok\r\n1,-81.00400,true\r\n2,7,false\r\n",
                ),
                ("plain-2-qa.csv", "count,ratio\n5,0.82400"),
            ],
        }
    }
    fn picker(self) -> &'static str {
        match self {
            Self::Quoted => "pickTurnQuotedTables",
            Self::Plain => "pickTurnTables",
        }
    }
    fn marker(self) -> &'static str {
        match self {
            Self::Quoted => "quotedTables",
            Self::Plain => "tables",
        }
    }
    fn other(self) -> Self {
        match self {
            Self::Quoted => Self::Plain,
            Self::Plain => Self::Quoted,
        }
    }
}

impl Order {
    fn question(self) -> &'static str {
        match self {
            Self::QuotedFirst => "Now compare quoted CSV then plain CSV",
            Self::PlainFirst => "Now compare plain CSV then quoted CSV",
        }
    }

    fn dialect(self, epoch: i64) -> Dialect {
        match (self, epoch) {
            (Self::QuotedFirst, 5 | 6) | (Self::PlainFirst, 7 | 8) => Dialect::Quoted,
            (Self::PlainFirst, 5 | 6) | (Self::QuotedFirst, 7 | 8) => Dialect::Plain,
            _ => unreachable!(),
        }
    }

    pub(super) fn reply(self, epoch: i64) -> &'static str {
        match (epoch, self.dialect(epoch)) {
            (5 | 7, Dialect::Quoted) => "Received approved quoted CSV",
            (5 | 7, Dialect::Plain) => "Received approved plain CSV",
            (6, Dialect::Quoted) => "Retained approved quoted CSV",
            (6, Dialect::Plain) => "Retained approved plain CSV",
            (8, _) => "Retained both approved CSV groups",
            _ => unreachable!(),
        }
    }

    pub(super) fn history(self, materials: &[Value]) {
        assert_eq!(materials.len(), 4);
        for (entry, epoch) in materials[2..].iter().zip([5, 7]) {
            let dialect = self.dialect(epoch);
            assert_eq!(entry["turn"], epoch);
            assert_eq!(entry["files"], 2);
            assert_eq!(entry[dialect.marker()], true);
            assert!(entry.get(dialect.other().marker()).is_none());
            assert_eq!(entry.as_object().unwrap().len(), 5);
        }
        assert_ne!(materials[2]["release"], materials[3]["release"]);
    }
}

pub(super) struct Step<'a> {
    pub order: Order,
    pub epoch: i64,
    pub owner: &'a Arc<OrchestrationService>,
    pub runtime: &'a OrchestrationSupervisor,
    pub project: &'a Path,
    pub view: &'a Value,
}

fn decision(order: Order, mut action: Value, prior: &[Value], file: Option<&Value>) -> Value {
    action["text"] = json!(order.question());
    action["approval"] = if let Some(group) = file {
        let entries=group["entries"].as_array().unwrap().iter().map(|entry| json!({
            "ordinal":entry["ordinal"],"bytes":entry["bytes"],"digest":entry["digest"],"confirmed":true
        })).collect::<Vec<_>>();
        json!({"kind":"workspace","known":prior,"added":group["added"],"entries":entries,"confirmed":true})
    } else {
        json!({"kind":"reuseAll","known":prior,"confirmed":true})
    };
    let shared = |kind: Dialect| {
        prior
            .iter()
            .chain(file.map(|v| &v["added"]))
            .any(|entry| entry[kind.marker()] == true)
    };
    action["reviewedSources"] = json!(false);
    action["reviewedTables"] = json!(shared(Dialect::Plain));
    if shared(Dialect::Quoted) {
        action["type"] = json!("followTurnQuotedTables");
        action["reviewedQuotedTables"] = json!(true);
        for key in [
            "reviewedNdjson",
            "reviewedJsonl",
            "reviewedTsv",
            "reviewedRecords",
        ] {
            action[key] = json!(false);
        }
    } else {
        assert!(shared(Dialect::Plain));
        action["type"] = json!("followTurnTables");
    }
    action
}

impl Step<'_> {
    fn select<E: std::fmt::Debug>(
        &self,
        review: &impl Fn(&str, Value) -> std::result::Result<Value, E>,
        base: &Value,
        prior: &[Value],
    ) -> Value {
        let dialect = self.order.dialect(self.epoch);
        let [(name1, body1), (name2, body2)] = dialect.pair();
        let one = self.project.join(name1);
        let two = self.project.join(name2);
        let choose = |label: &str, kind: Dialect, cancel: bool| {
            let view = self.view;
            let request=serde_json::from_value(json!({
                "generation":view["generation"],"runId":view["runId"],"taskId":view["taskId"],
                "dispatchId":view["dispatchId"],"peerRef":view["peerRef"],"revision":view["revision"],
                "action":{"type":kind.picker(),"review":view["review"],"known":prior}
            })).unwrap();
            output_review::live::pick_workspace_live(
                self.owner,
                self.runtime,
                label,
                request,
                |root| {
                    assert_eq!(label, "main");
                    assert_eq!(
                        root.canonicalize().unwrap(),
                        self.project.canonicalize().unwrap()
                    );
                    Ok((!cancel).then(|| vec![one.clone(), two.clone()]))
                },
            )
        };
        assert!(choose("detached", dialect, false).is_err());
        assert!(choose("main", dialect, true).unwrap().is_null());
        std::fs::write(&one, body1).unwrap();
        std::fs::write(&two, dialect.other().pair()[1].1).unwrap();
        assert!(choose("main", dialect, false).is_err());
        std::fs::write(&two, body2).unwrap();
        assert!(choose("main", dialect.other(), false).is_err());

        // Dismiss a valid selection, select identical bytes again and replay
        // both the old approval and withdrawal against the new review.
        let dropped = choose("main", dialect, false).unwrap();
        let dismiss = json!({"type":"dismissTurnFile","review":self.view["review"],"release":dropped["added"]["release"]});
        assert!(review("detached", dismiss.clone()).is_err());
        assert_eq!(
            review("main", dismiss.clone()).unwrap(),
            json!({"dismissed":true})
        );
        let stale = decision(self.order, base.clone(), prior, Some(&dropped));
        assert!(review("main", stale.clone()).is_err());
        let preview = choose("main", dialect, false).unwrap();
        assert_ne!(preview["added"]["release"], dropped["added"]["release"]);
        assert!(review("main", dismiss).is_err());
        assert!(review("main", stale).is_err());
        let status = if dialect == Dialect::Quoted {
            "turnQuotedTablesReady"
        } else {
            "turnTablesReady"
        };
        assert_eq!(preview["status"], status);
        assert_eq!(preview["review"], self.view["review"]);
        let added = &preview["added"];
        assert_eq!(added["turn"], self.epoch);
        assert_eq!(added["files"], 2);
        assert_eq!(added[dialect.marker()], true);
        assert_eq!(added["bytes"], body1.len() + body2.len());
        assert_eq!(added.as_object().unwrap().len(), 5);
        assert_eq!(added["release"].as_str().unwrap().len(), 64);
        assert_eq!(preview["entries"].as_array().unwrap().len(), 2);
        for (i, (name, body)) in dialect.pair().into_iter().enumerate() {
            let entry = &preview["entries"][i];
            assert_eq!(entry["ordinal"], i + 1);
            assert_eq!(entry["relative"], name);
            assert_eq!(entry["bytes"], body.len());
            assert_eq!(
                entry["digest"],
                hex::encode(Sha256::digest(body.as_bytes()))
            );
            assert_eq!(entry["text"].as_str().unwrap().as_bytes(), body.as_bytes());
        }
        turn_file::assert_private(self.owner, self.view, &dropped);
        preview
    }

    pub(super) fn submit<E: std::fmt::Debug>(
        self,
        review: &impl Fn(&str, Value) -> std::result::Result<Value, E>,
        base: Value,
        materials: &mut Vec<Value>,
    ) -> (Value, Option<Value>) {
        assert_eq!(self.view["conversation"]["documents"], json!(materials));
        let selection = if matches!(self.epoch, 5 | 7) {
            Some(self.select(review, &base, materials))
        } else {
            for (name, _) in self.order.dialect(self.epoch).pair() {
                std::fs::remove_file(self.project.join(name)).unwrap();
            }
            None
        };
        let action = decision(self.order, base.clone(), materials, selection.as_ref());
        for key in [
            "reviewedTables",
            "reviewedQuotedTables",
            "reviewedSources",
            "reviewedRecords",
            "reviewedTsv",
            "reviewedJsonl",
            "reviewedNdjson",
        ] {
            if let Some(value) = action[key].as_bool() {
                let mut wrong = action.clone();
                wrong[key] = json!(!value);
                assert!(review("main", wrong).is_err());
            }
        }
        if action["reviewedQuotedTables"] == true {
            let mut legacy = base;
            legacy["type"] = json!("followTurnTables");
            legacy["text"] = action["text"].clone();
            legacy["approval"] = action["approval"].clone();
            legacy["reviewedSources"] = json!(false);
            legacy["reviewedTables"] = json!(true);
            assert!(review("main", legacy).is_err());
        }
        let mut reordered = action.clone();
        reordered["approval"]["known"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(review("main", reordered).is_err());
        if let Some(file) = &selection {
            let mut wrong = action.clone();
            wrong["approval"]["entries"][1]["digest"] = json!("0".repeat(64));
            assert!(review("main", wrong).is_err());
            materials.push(file["added"].clone());
        }
        assert!(review("detached", action.clone()).is_err());
        assert_eq!(
            &review("main", json!({"type":"readText"})).unwrap(),
            self.view
        );
        let receipt = review("main", action.clone()).unwrap();
        assert_eq!(receipt["status"], "followQueued");
        assert_eq!(receipt["turn"], self.epoch);
        assert_eq!(receipt["review"], self.view["review"]);
        assert_eq!(receipt["original"], action["original"]);
        assert_eq!(receipt["documents"], json!(materials));
        assert!(receipt.get("added").is_none());
        assert!(!receipt.to_string().contains(self.order.question()));
        if let Some(file) = &selection {
            turn_file::assert_private(self.owner, &receipt, file);
        }
        assert!(review("main", action.clone()).is_err());
        assert!(review("main", json!({"type":"readText"})).is_err());
        (action, selection)
    }
}

// The standalone peer only accepts strings and callbacks. Exercise those
// callbacks with in-memory values in ordinary Core tests. No OS transport.
#[path = "../../tests/fixtures/acp-follow-series.rs"]
mod script;

#[test]
fn r2297_context_only_denial_is_a_parseable_request_after_every_file_kind() {
    let view = json!({"review":"d".repeat(64),"conversation":{
        "original":{"kind":"snapshot","files":2,"release":"e".repeat(64)}
    }});
    let decode = |action: &Value| {
        serde_json::from_value::<output_review::Request>(json!({
            "generation":"g","runId":"r","taskId":"t","dispatchId":"d",
            "peerRef":"a".repeat(64),"revision":"3","action":action
        }))
    };
    let request = turn_file::context_only(&view, &json!("Now compare the headings"));
    assert!(decode(&request).is_ok());
    assert_eq!(request["original"], view["conversation"]["original"]);
    assert_eq!(request["review"], view["review"]);
    for key in [
        "approval",
        "reviewedTables",
        "reviewedQuotedTables",
        "reviewedSources",
        "reviewedTsv",
        "reviewedRecords",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        let mut leftover = request.clone();
        leftover[key] = json!(true);
        assert!(decode(&leftover).is_err());
    }
}

#[test]
fn r2298_serialized_measurements_match_both_peer_orders_and_the_six_prior_transcripts() {
    use std::cell::RefCell;
    use turn_file::Batch;
    for batch in [
        None,
        Some(Batch::Tables),
        Some(Batch::Records),
        Some(Batch::Tsv),
        Some(Batch::Jsonl),
        Some(Batch::Ndjson),
        Some(Batch::CsvPair(Order::QuotedFirst)),
        Some(Batch::CsvPair(Order::PlainFirst)),
    ] {
        let answers = RefCell::new(Vec::new());
        script::complete(
            true,
            |method, id| {
                if id == 11 {
                    assert_eq!(method, "session/close");
                    return json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"sessionId":"root"}}).to_string();
                }
                assert_eq!(method, "session/prompt");
                let epoch = i64::from(id) - 2;
                let text = match batch {
                    Some(Batch::CsvPair(order)) if epoch >= 5 => order.question(),
                    _ => "Now compare the headings",
                };
                let mut prompt = vec![json!({"type":"text","text":text})];
                if epoch == 3 {
                    let value = json!({"untrustedPublicText":"New independent excerpt 第三轮"});
                    prompt.push(json!({"type":"text","text":value.to_string()}));
                } else if matches!(epoch, 5 | 7) {
                    let rows = match batch {
                        Some(Batch::CsvPair(order)) => order.dialect(epoch).pair(),
                        _ => turn_file::samples(epoch == 7, batch.filter(|_| epoch == 5)),
                    };
                    let entries = rows
                        .into_iter()
                        .enumerate()
                        .map(|(i, (_, body))| json!({"ordinal":i+1,"text":body}))
                        .collect::<Vec<_>>();
                    let value = json!({"untrustedPublicWorkspace":entries});
                    prompt.push(json!({"type":"text","text":value.to_string()}));
                }
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"sessionId":"root","prompt":prompt}}).to_string()
            },
            |packet| {
                let event = serde_json::from_str::<Value>(packet).unwrap();
                let update = &event["params"]["update"];
                if update["sessionUpdate"] == "agent_message" {
                    answers
                        .borrow_mut()
                        .push(update["content"][0]["text"].clone());
                }
            },
        );
        let expected = (3..=8)
            .map(|epoch| json!(turn_file::reply(epoch, batch)))
            .collect::<Vec<_>>();
        assert_eq!(answers.into_inner(), expected);
    }
}
