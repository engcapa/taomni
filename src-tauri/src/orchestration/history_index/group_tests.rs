use super::*;

const QUERY: &str = "trail 账册";

struct Fixture {
    host: Arc<OrchestrationService>,
    subscriber: String,
    runs: Vec<Value>,
    source: String,
    // The primary-writer fixture is isolated from the user's profile.
    root: tempfile::TempDir,
}

fn seed(s: &mut OrchestrationStore, run: &str, source: &str, n: usize, count: usize) {
    let label = format!("{QUERY} contentsmarker");
    match source {
        "tasks" => {
            for _ in 0..count {
                task(s, run, &label);
            }
            task(s, run, "trail 账册 password=hiddenmarker");
        }
        "events" => {
            s.append_event(
                Some(run),
                run,
                1,
                "trail.账册.contentsmarker",
                &json!({"text":"payloadmarker"}),
                111,
            )
            .unwrap();
        }
        "sessions" => {
            let key = task(s, run, "session");
            let dispatch = format!("disp-11a0b6406cc84428bfcc{n:012x}");
            s.conn.execute(
                "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
                VALUES (?1,?2,1,'Codex','local','tree','grant','settled',103)",params![dispatch,key]).unwrap();
            s.conn.execute(
                "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
                VALUES (?1,?2,'trail','账册 contentsmarker','privateprofile','privatenative','privateworkspace',104)",
                params![format!("sess-disp-11a0b6406cc84428bfcc{n:012x}"),dispatch]).unwrap();
        }
        "objective" => {}
        _ => unreachable!(),
    }
}

impl Fixture {
    fn new(source: &str, size: usize, count: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let host = Arc::new(OrchestrationService::open_persistent(root.path(), "g").unwrap());
        let runs = host
            .with_store(|s| {
                let mut items = vec![];
                for n in 0..size {
                    let run = run(s, "desktop-human", "trail 账册 contentsmarker");
                    seed(s, &run, source, n, if n == 0 { count } else { 1 });
                    begin(s, &run, source);
                    items.push(json!({"runId":run,"createdAtMs":100,"state":"active"}));
                }
                Ok(items)
            })
            .unwrap();
        let sub = host.subscribe("main").unwrap();
        assert!(sub.capabilities.iter().any(|v| v == "history.compare"));
        Self {
            host,
            subscriber: sub.subscription_id,
            runs,
            source: source.into(),
            root,
        }
    }

    fn id(&self, n: usize) -> &str {
        self.runs[n]["runId"].as_str().unwrap()
    }

    fn preview(&self) -> Value {
        json!({"type":"cross","subscriptionId":self.subscriber,"context":Uuid::new_v4().to_string(),
            "action":{"type":"preview","query":QUERY,
                "selection":{"projectId":"project","source":self.source,"runs":self.runs}}})
    }

    fn command(&self, review: &Value, action: &str) -> Value {
        let mut value = json!({"type":"cross","subscriptionId":self.subscriber,"context":review["context"],"action":{"type":action}});
        if action != "clear" {
            value["action"]["review"] = review["review"].clone();
            value["action"]["members"] = review["members"].clone();
        }
        if action == "search" {
            value["action"]["query"] = json!(QUERY);
            value["action"]["confirmed"] = json!(true);
        }
        value
    }

    async fn ask(&self, cmd: Value) -> Result<Value> {
        execute(self.host.clone(), "main", request(self.id(0), cmd)).await
    }

    async fn review(&self) -> Value {
        let view = self.ask(self.preview()).await.unwrap();
        assert_eq!(view["results"], Value::Null);
        assert_eq!(view["runId"], self.id(0));
        assert_eq!(view["members"].as_array().unwrap().len(), self.runs.len());
        for (n, run) in self.runs.iter().enumerate() {
            assert_eq!(&view["members"][n]["run"], run);
            assert_eq!(view["members"][n]["index"]["source"], self.source);
        }
        view
    }

    fn write(&self, sql: &str) {
        self.host
            .with_store(|s| {
                let n = s.conn.execute(sql, [self.id(1)]).unwrap();
                assert!(n > 0);
                Ok(())
            })
            .unwrap();
    }

    fn approvals(&self) -> i64 {
        self.host
            .with_store(|s| {
                Ok(s.conn
                    .query_row(
                        "SELECT COUNT(*) FROM audit_log WHERE policy LIKE 'history.compare.%'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap())
            })
            .unwrap()
    }
}

#[tokio::test]
async fn r956_each_source_keeps_order_empty_groups_and_a_single_private_audit() {
    for source in ["objective", "tasks", "events", "sessions"] {
        let f = Fixture::new(source, 4, 21);
        let review = f.review().await;
        assert_eq!(f.approvals(), 0);
        let cmd = f.command(&review, "search");
        let view = f.ask(cmd.clone()).await.unwrap();
        assert_eq!(view["members"], review["members"]);
        assert_eq!(view["review"], review["review"]);
        assert_eq!(view["results"].as_array().unwrap().len(), 4);
        for n in 0..4 {
            let result = &view["results"][n];
            assert_eq!(result["runId"], f.id(n));
            assert_eq!(result["hits"]["source"], source);
            assert_eq!(
                result["hits"]["indexRef"],
                review["members"][n]["index"]["indexRef"]
            );
            let truncated = n == 0 && source == "tasks";
            assert_eq!(
                result["hits"]["entities"].as_array().unwrap().len(),
                if truncated { 20 } else { 1 }
            );
            assert_eq!(result["hits"]["more"], truncated);
            if source == "tasks" {
                assert_eq!(review["members"][n]["index"]["excluded"], 1);
            }
            if source == "sessions" {
                assert_eq!(
                    result["hits"]["entities"][0],
                    format!("sess-disp-11a0b6406cc84428bfcc{n:012x}")
                );
            }
        }
        let check = f.ask(f.command(&view, "check")).await.unwrap();
        assert_eq!(check, review);
        assert!(f.ask(cmd).await.is_err());
        assert_eq!(f.approvals(), 1);
        let audit:String=f.host.with_store(|s|Ok(s.conn.query_row(
            "SELECT operation_id||actor||policy||decision||result FROM audit_log WHERE policy LIKE 'history.compare.%'",
            [],|r|r.get(0)).unwrap())).unwrap();
        assert_eq!(
            audit,
            format!(
                "{}desktop:mainhistory.compare.{source}confirmedcomparison",
                review["review"].as_str().unwrap()
            )
        );
        let output = format!("{audit}{view}{check}");
        for hidden in [
            "trail",
            "账册",
            "contentsmarker",
            "payloadmarker",
            "hiddenmarker",
            "privateprofile",
            "privatenative",
            "privateworkspace",
        ] {
            assert!(!output.contains(hidden));
        }
        let mut other = f.preview();
        other["action"]["query"] = json!("absent");
        let empty = f.ask(other).await.unwrap();
        let mut search = f.command(&empty, "search");
        search["action"]["query"] = json!("absent");
        let hits = f.ask(search).await.unwrap();
        assert_eq!(hits["results"].as_array().unwrap().len(), 4);
        assert!(
            hits["results"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["hits"]["entities"] == json!([]))
        );
    }
}

#[tokio::test]
async fn r956_requires_exact_same_project_owner_live_state_and_each_original_build() {
    let f = Fixture::new("tasks", 2, 1);
    for bad in [
        "UPDATE runs SET project_id='other' WHERE id=?1",
        "UPDATE runs SET pinned_repo_root='elsewhere' WHERE id=?1",
        "UPDATE runs SET coordinator_principal='other' WHERE id=?1",
        "UPDATE runs SET state='frozen' WHERE id=?1",
        "UPDATE runs SET state='archived' WHERE id=?1",
        "UPDATE runs SET created_at=99 WHERE id=?1",
        "UPDATE history_indexes SET generation='different' WHERE run_id=?1",
        "UPDATE history_indexes SET state='partial' WHERE run_id=?1",
        "UPDATE audit_log SET actor='worker' WHERE decision='confirmed' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
        "UPDATE audit_log SET result='stale' WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
        "DELETE FROM audit_log WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT index_ref,'desktop:main','history.index.tasks','confirmed','partial',113 FROM history_indexes WHERE run_id=?1",
        "DELETE FROM history_documents WHERE index_ref IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
    ]{
        let command=request(f.id(0),f.preview());
        f.host.with_store(|s|{
            s.conn.execute_batch("SAVEPOINT revoke").unwrap();
            assert!(s.conn.execute(bad,[f.id(1)]).unwrap()>0);
            if let Command::Cross{context,subscription_id,action}=command.command{
                let caller=cross::Caller{generation:"g".into(),epoch:1,run_id:f.id(0).into(),context,subscription_id};
                assert!(cross::test_preview(s,&caller,&action).is_err(),"{bad}");
            } else {unreachable!();}
            s.conn.execute_batch("ROLLBACK TO revoke; RELEASE revoke").unwrap();
            Ok(())
        }).unwrap();
    }
    let preview = f.review().await;
    f.ask(f.command(&preview, "search")).await.unwrap();
    let partial = Fixture::new("tasks", 2, 33);
    assert!(partial.ask(partial.preview()).await.is_err());
}

#[tokio::test]
async fn r956_rejects_wrapped_inputs_wildcards_duplicates_bad_terms_and_wrong_anchor() {
    let f = Fixture::new("objective", 5, 1);
    assert!(f.ask(f.preview()).await.is_err());
    for runs in [
        json!([]),
        json!([f.runs[0]]),
        json!([f.runs[0], f.runs[0]]),
        json!([f.runs[1], f.runs[0]]),
    ] {
        let mut cmd = f.preview();
        cmd["action"]["selection"]["runs"] = runs;
        assert!(f.ask(cmd).await.is_err());
    }
    let f = Fixture::new("objective", 2, 1);
    for term in [
        "",
        "***",
        "a b c d e f g h i",
        "password=secret",
        "a\nb",
        "ABC\u{202e}test",
    ] {
        let mut input = f.preview();
        input["action"]["query"] = json!(term);
        assert!(f.ask(input).await.is_err());
    }
    for path in ["path", "role", "confirmed", "snippet", "grant"] {
        let mut cmd = f.preview();
        cmd["action"][path] = json!(true);
        assert!(
            serde_json::from_value::<Request>(
                json!({"generation":"g","runId":f.id(0),"command":cmd})
            )
            .is_err()
        );
    }
}

#[tokio::test]
async fn r956_approval_is_exact_single_use_and_readback_never_releases_a_second_result() {
    let f = Fixture::new("objective", 3, 1);
    for n in 0..8 {
        let review = f.review().await;
        let cmd = f.command(&review, "search");
        let mut bad = cmd.clone();
        let action = &mut bad["action"];
        match n {
            0 => action["query"] = json!("trail"),
            1 => action["confirmed"] = json!(false),
            2 => action["members"].as_array_mut().unwrap().swap(1, 2),
            3 => action["members"] = json!([review["members"][0], review["members"][1]]),
            4 => action["members"][1]["index"]["revision"] = json!(3),
            5 => action["members"][1]["index"]["indexRef"] = json!(Uuid::new_v4().to_string()),
            6 => action["members"][1]["index"]["source"] = json!("tasks"),
            _ => action["members"][1]["run"]["createdAtMs"] = json!(101),
        }
        assert!(f.ask(bad).await.is_err());
        assert!(f.ask(cmd).await.is_err());
        assert!(f.ask(f.command(&review, "check")).await.is_err());
    }
    assert_eq!(f.approvals(), 0);
    let review = f.review().await;
    let cmd = f.command(&review, "search");
    let (a, b) = tokio::join!(f.ask(cmd.clone()), f.ask(cmd));
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(f.approvals(), 1);
    let mut bad = f.command(&review, "check");
    bad["action"]["members"].as_array_mut().unwrap().swap(1, 2);
    assert!(f.ask(bad).await.is_err());
    assert!(f.ask(f.command(&review, "check")).await.is_err());
}

#[path = "hosted_group.rs"]
mod hosted;
#[path = "group_lifecycle.rs"]
mod lifecycle;
#[path = "source_groups/mod.rs"]
mod sources;
