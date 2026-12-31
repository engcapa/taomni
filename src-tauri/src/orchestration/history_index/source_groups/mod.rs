//! Real owner IPC and SQLite FTS using the same isolated, generated run
//! fixtures as the original same-source comparison. No user files are read.
use super::*;

mod changes;
mod hosted;
mod permissions;

struct Mixed {
    owner: Fixture,
    members: Vec<Value>,
}

impl std::ops::Deref for Mixed {
    type Target = Fixture;
    fn deref(&self) -> &Fixture {
        &self.owner
    }
}

impl Mixed {
    fn build(sources: &[&str], size: usize) -> Self {
        let f = Fixture::new("objective", sources.len(), 1);
        let members = f
            .host
            .with_store(|s| {
                let mut members = vec![];
                for (n, &source) in sources.iter().enumerate() {
                    let id = f.id(n);
                    let index = if source == "objective" {
                        Index::load(s, id, Source::Objective)
                            .unwrap()
                            .unwrap()
                            .status()
                    } else {
                        seed(s, id, source, n, size);
                        if source == "events" {
                            for ordinal in 1..size {
                                s.append_event(
                                    Some(id),
                                    id,
                                    1,
                                    "trail.账册.contentsmarker",
                                    &json!({"text":"payloadmarker"}),
                                    111 + ordinal as i64,
                                )
                                .unwrap();
                            }
                        }
                        begin(s, id, source)
                    };
                    members.push(json!({"run":f.runs[n],"index":index}));
                }
                Ok(members)
            })
            .unwrap();
        assert!(
            f.host
                .subscribe("main")
                .unwrap()
                .capabilities
                .iter()
                .any(|v| v == "history.sources")
        );
        Self { owner: f, members }
    }

    fn pair() -> Self {
        Self::build(&["objective", "tasks"], 2)
    }

    fn offer(&self, query: &str) -> Value {
        let entries = self
            .members
            .iter()
            .map(|m| json!({"run":m["run"],"source":m["index"]["source"]}))
            .collect::<Vec<_>>();
        json!({"type":"cross","subscriptionId":self.subscriber,"context":Uuid::new_v4().to_string(),
            "action":{"type":"previewSources","query":query,
              "selection":{"projectId":"project","anchor":self.members[0]["index"],"entries":entries}}})
    }

    async fn offered(&self) -> Value {
        let view = self.ask(self.offer(QUERY)).await.unwrap();
        assert_eq!(view["members"].as_array().unwrap(), &self.members);
        assert_eq!(view["approvedCount"], 0);
        assert_eq!(view["limit"], 20);
        assert_eq!(view["results"], Value::Null);
        assert!(view["challenge"].is_string());
        view
    }

    fn approve(&self, view: &Value) -> Value {
        let n = view["approvedCount"].as_u64().unwrap() as usize;
        json!({"type":"cross","subscriptionId":self.subscriber,"context":view["context"],
            "action":{"type":"approveSource","query":QUERY,"review":view["review"],
                "challenge":view["challenge"],"members":view["members"],"target":view["members"][n],"confirmed":true}})
    }

    fn check(&self, view: &Value) -> Value {
        json!({"type":"cross","subscriptionId":self.subscriber,"context":view["context"],
            "action":{"type":"checkSources","review":view["review"],
             "members":view["members"],"projection":view["results"]}})
    }

    async fn first(&self) -> Value {
        let before = self.offered().await;
        let next = self.ask(self.approve(&before)).await.unwrap();
        assert_eq!(next["approvedCount"], 1);
        assert_ne!(next["challenge"], before["challenge"]);
        assert_eq!(next["results"], Value::Null);
        next
    }

    async fn complete(&self) -> Value {
        let mut view = self.offered().await;
        for _ in &self.members {
            view = self.ask(self.approve(&view)).await.unwrap();
        }
        assert_eq!(view["challenge"], Value::Null);
        assert_eq!(
            view["results"].as_array().unwrap().len(),
            self.members.len()
        );
        view
    }

    fn ledger(&self) -> Vec<String> {
        self.host
            .with_store(|s| {
                let mut stmt = s
                    .conn
                    .prepare(
                        "SELECT operation_id||actor||policy||decision||result
                 FROM audit_log WHERE policy LIKE 'history.sources.%' ORDER BY id",
                    )
                    .unwrap();
                let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>().unwrap())
            })
            .unwrap()
    }
}

#[tokio::test]
async fn r1346_four_distinct_fts_sources_require_separate_decisions_and_one_global_limit() {
    let f = Mixed::build(&["objective", "tasks", "events", "sessions"], 24);
    let mut view = f.offered().await;
    let mut seen = BTreeSet::new();
    for i in 0..4 {
        assert!(seen.insert(view["challenge"].as_str().unwrap().to_owned()));
        assert_eq!(view["approvedCount"], json!(i));
        assert_eq!(view["results"], Value::Null);
        assert_eq!(view["members"].as_array().unwrap(), &f.members);
        assert!(f.ledger().is_empty());
        let command = f.approve(&view);
        let next = f.ask(command.clone()).await.unwrap();
        assert!(f.ask(command).await.is_err());
        assert_eq!(view["review"], next["review"]);
        assert_eq!(view["expiresAtMs"], next["expiresAtMs"]);
        view = next;
    }
    assert_eq!(view["approvedCount"], 4);
    assert!(view["challenge"].is_null());
    assert_eq!(view["members"][1]["index"]["excluded"], 1);
    let audit = f.ledger();
    assert_eq!(audit.len(), 4);
    for (n, size) in [1, 9, 9, 1].into_iter().enumerate() {
        let group = &view["results"][n];
        assert_eq!(group["runId"], f.id(n));
        for attr in ["source", "revision", "indexRef"] {
            assert_eq!(group["hits"][attr], f.members[n]["index"][attr]);
        }
        assert_eq!(group["hits"]["entities"].as_array().unwrap().len(), size);
        assert_eq!(group["hits"]["more"], n == 1 || n == 2);
        let source = f.members[n]["index"]["source"].as_str().unwrap();
        assert_eq!(
            audit[n],
            format!(
                "{}desktop:mainhistory.sources.{source}confirmedsource-group",
                view["review"].as_str().unwrap()
            )
        );
        assert!(!audit[n].contains(f.id(n)));
    }
    let read = f.ask(f.check(&view)).await.unwrap();
    assert_eq!(read["members"], view["members"]);
    assert_eq!(read["results"], Value::Null);
    assert_eq!(read["challenge"], Value::Null);
    assert_eq!(read["approvedCount"], 4);
    let text = format!("{view}{read}{audit:?}");
    for marker in [
        "trail",
        "账册",
        "contentsmarker",
        "hiddenmarker",
        "payloadmarker",
        "privateprofile",
        "privatenative",
        "privateworkspace",
        "specmarker",
        "password=",
    ] {
        assert!(!text.contains(marker));
    }
}

#[tokio::test]
async fn r1346_empty_or_short_sources_do_not_steal_other_slots_and_order_is_preserved() {
    let f = Mixed::build(&["tasks", "sessions", "objective"], 21);
    let view = f.complete().await;
    assert_eq!(
        view["results"][0]["hits"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        18
    );
    assert_eq!(view["results"][0]["hits"]["more"], true);
    assert_eq!(
        view["results"][1]["hits"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(view["results"][2]["hits"]["entities"], json!([f.id(2)]));
    for q in ["absent", "crossed 账册", "账册", "TRAIL"] {
        let mut v = f.ask(f.offer(q)).await.unwrap();
        for _ in &f.members {
            let mut command = f.approve(&v);
            command["action"]["query"] = json!(q);
            v = f.ask(command).await.unwrap();
        }
        if matches!(q, "absent" | "crossed 账册") {
            let groups = v["results"].as_array().unwrap();
            assert_eq!(groups.len(), 3);
            for group in groups {
                assert_eq!(group["hits"]["entities"], json!([]));
                assert_eq!(group["hits"]["more"], false);
            }
        } else {
            assert_eq!(v["results"], view["results"]);
        }
        assert!(f.ask(f.check(&v)).await.unwrap()["results"].is_null());
    }
}

#[tokio::test]
async fn r1346_first_extra_slot_follows_order_without_dropping_a_nonempty_member() {
    let f = Mixed::build(&["events", "objective", "tasks"], 21);
    let view = f.complete().await;
    for (i, size) in [10, 1, 9].into_iter().enumerate() {
        assert_eq!(
            view["results"][i]["hits"]["entities"]
                .as_array()
                .unwrap()
                .len(),
            size
        );
        assert_eq!(view["results"][i]["hits"]["more"], size > 1);
    }
}

#[tokio::test]
async fn r1346_replayed_or_concurrent_approval_never_moves_two_positions() {
    let f = Mixed::pair();
    let view = f.offered().await;
    let cmd = f.approve(&view);
    let (a, b) = tokio::join!(f.ask(cmd.clone()), f.ask(cmd.clone()));
    assert_ne!(a.is_ok(), b.is_ok());
    let next = a.or(b).unwrap();
    assert_eq!(next["approvedCount"], 1);
    assert!(f.ask(cmd).await.is_err());
    let action = f.approve(&next);
    let (a, b) = tokio::join!(f.ask(action.clone()), f.ask(action));
    assert_ne!(a.is_ok(), b.is_ok());
    let output = a.or(b).unwrap();
    assert_eq!(output["approvedCount"], 2);
    assert_eq!(f.ledger().len(), 2);
    assert!(f.ask(f.check(&output)).await.unwrap()["results"].is_null());
}

#[tokio::test]
async fn r1346_single_run_and_same_source_comparisons_keep_their_separate_contracts() {
    let f = Mixed::pair();
    let mixed = f.offered().await;
    assert!(f.ask(f.command(&mixed, "search")).await.is_err());
    let one = f.ask(f.approve(&mixed)).await.unwrap();
    let other = f.review().await;
    assert!(f.ask(f.approve(&one)).await.is_err());
    let mut bad = f.approve(&one);
    bad["context"] = other["context"].clone();
    bad["action"]["review"] = other["review"].clone();
    assert!(f.ask(bad).await.is_err());
    let old = f.ask(f.command(&other, "search")).await.unwrap();
    assert_eq!(old["results"].as_array().unwrap().len(), 2);
    assert!(f.ask(f.check(&old)).await.is_err());
    assert_eq!(f.ask(f.command(&old, "check")).await.unwrap(), other);
    let snapshot = f
        .ask(json!({"type":"query","query":QUERY,"indexes":[binding(&f.members[0]["index"])]}))
        .await
        .unwrap();
    assert_eq!(snapshot["results"][0]["entities"], json!([f.id(0)]));
    assert!(f.ledger().is_empty());
}
