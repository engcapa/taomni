use super::{COMMAND, Recipe, Scope};
use crate::orchestration::worker_sessions as sessions;
use crate::orchestration::{
    billing_admission,
    contract::{CreateRunParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse, PrincipalRole},
    ipc::{ProxyLease, cli_pairing, handle_ipc_envelope},
    service::OrchestrationService,
    store::now_ms,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc};

const INPUT: &str = "test_case.py";
const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BRANCH: &str = "taomni/attempt/owned";
const CODE: &str = "import unittest\nclass Suite(unittest.TestCase):\n def test_unit(self): self.assertEqual(1,1)\n";

struct Fixture {
    owner: Arc<OrchestrationService>,
    lease: ProxyLease,
    task: String,
    tree: PathBuf,
    head: PathBuf,
    _temp: tempfile::TempDir,
}
impl Fixture {
    fn new(scope: Scope) -> Self {
        let temp = crate::orchestration::store::snapshot::temporary(
            &std::env::temp_dir(),
            "language-job-",
        )
        .unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = root.join("repo");
        let tree = root.join("wt");
        let common = repo.join(".git");
        let local = common.join("worktrees/wt");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(common.join("refs/heads/taomni/attempt")).unwrap();
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&tree).unwrap();
        let head = common.join("refs/heads").join(BRANCH);
        fs::write(tree.join(".git"), format!("gitdir: {}\n", local.display())).unwrap();
        fs::write(
            local.join("gitdir"),
            format!("{}\n", tree.join(".git").display()),
        )
        .unwrap();
        fs::write(local.join("commondir"), "../..\n").unwrap();
        fs::write(local.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap();
        fs::write(&head, format!("{BASE}\n")).unwrap();
        fs::write(tree.join(INPUT), CODE).unwrap();
        let owner = Arc::new(OrchestrationService::open_persistent(&root, "g").unwrap());
        let now = now_ms();
        let claim=owner.commit(|s|{
            let input=CreateRunParams{project_id:"example".into(),base_ref:"main".into(),objective:"inspect".into(),
                lead_agent:"Codex".into(),policy_ref:None};
            let requested=["worktree:read".to_owned(),scope.action().to_owned()];
            let(run,_,_)=s.create_scoped_plan("desktop-human",&input,&requested[1..],now)?;
            s.approve_or_cancel_plan(&run,"desktop-human","approve",Some("example"),Some("main"),Some(&requested),now)?;
            let (claim,_)=billing_admission::claim(s,true,now)?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id,now)?;
            s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                VALUES('wt',?1,?2,?3,?4,?5,?6,?7,?8)",
                params![claim.run_id,claim.task_id,repo.to_str(),tree.to_str(),BRANCH,BASE,claim.dispatch_id,now]).unwrap();
            Ok(claim)
        }).unwrap();
        let lease = owner
            .leases
            .issue(
                format!("worker:{}", claim.task_id),
                PrincipalRole::Worker,
                "g",
                owner.instance_id(),
                Some(claim.run_id),
                Some(claim.dispatch_id),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        Self {
            owner,
            lease,
            task: claim.task_id,
            tree,
            head,
            _temp: temp,
        }
    }

    fn request(&self, cmd: Value) -> sessions::Request {
        serde_json::from_value(json!({"generation":"g","taskId":self.task,"dispatchId":self.lease.dispatch_id,"command":cmd})).unwrap()
    }
    fn command(&self, cmd: Value) -> sessions::Result<Value> {
        self.request(cmd)
            .apply_for(&self.owner, self.owner.vault_epoch(), COMMAND)
    }
    fn inspect(&self, recipe: Recipe) -> sessions::Result<Value> {
        self.command(json!({"type":"inspect","recipe":recipe,"relativePath":INPUT}))
    }
    fn invoke(&self, params: Value) -> OrchestrationResponse {
        handle_ipc_envelope(
            &self.owner,
            &self.owner.leases,
            &json!({
                "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":self.owner.instance_id(),
                    "leaseToken":self.lease.token,"capabilities":["cli",cli_pairing()]},
                "request":{"requestId":"b".repeat(64),"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,"params":params}
            }),
            "cli",
        )
    }
}

#[tokio::test]
async fn r141_workspace_job_binds_one_read_only_source_and_rejects_swaps_and_other_endpoints() {
    let recipe = Recipe::PythonTests;
    let available = recipe.available();
    if !available {
        assert!(recipe.require(Scope::Test, INPUT).is_err());
        return;
    }
    let f = Fixture::new(Scope::Test);
    assert!(
        sessions::execute_workspace(
            f.owner.clone(),
            "detached",
            f.request(json!({"type":"list"}))
        )
        .await
        .is_err()
    );
    let options = f.command(json!({"type":"list"})).unwrap();
    assert!(
        options["recipes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["action"] == "workspace.test")
    );
    assert!(f.inspect(Recipe::PythonBytecode).is_err());
    assert!(
        f.command(json!({"type":"review","targetRef":"other","route":{"mode":"direct"}}))
            .is_err()
    );
    let preview = f.inspect(recipe).unwrap();
    assert_eq!(preview["target"]["head"], BASE);
    assert_eq!(preview["target"]["relativePath"], INPUT);
    assert!(!preview.to_string().contains("Suite"));
    let cmd = json!({"type":"start","review":preview["review"],"confirmed":true});
    assert!(
        f.request(cmd.clone())
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    fs::write(f.tree.join(INPUT), "changed").unwrap();
    assert!(f.command(cmd).is_err());
    let preview = f.inspect(recipe).unwrap();
    fs::write(&f.head, format!("{}\n", "b".repeat(40))).unwrap();
    assert!(
        f.command(json!({"type":"start","review":preview["review"],"confirmed":true}))
            .is_err()
    );
    assert_eq!(
        f.command(json!({"type":"history"})).unwrap()["items"],
        json!([])
    );
}

#[tokio::test]
async fn r141_workspace_uses_immutable_exit_receipts_and_never_treats_cli_as_a_launcher() {
    let recipe = Recipe::PythonBytecode;
    if !recipe.available() {
        assert!(recipe.require(Scope::Build, INPUT).is_err());
        return;
    }
    let f = Fixture::new(Scope::Build);
    let preview = f.inspect(recipe).unwrap();
    let review = f
        .owner
        .worker_sessions
        .take_for(
            f.lease.dispatch_id.as_deref().unwrap(),
            &f.task,
            preview["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            COMMAND,
        )
        .unwrap();
    let op = sessions::Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    let take = json!({"action":"workspace.build","operationId":op.id});
    assert!(!f.invoke(take.clone()).ok);
    assert!(
        !f.invoke(json!({"action":"workspace.build","operationId":op.id,"argv":["--bad"]}))
            .ok
    );
    let invalid = sessions::Projection::Process {
        recipe: Recipe::PythonTests,
        exit: 0,
    };
    assert!(op.publish(invalid).is_err());
    op.publish(sessions::Projection::Process { recipe, exit: 1 })
        .unwrap();
    assert!(
        !f.invoke(json!({"action":"workspace.test","operationId":op.id}))
            .ok
    );
    assert!(
        !f.invoke(json!({"action":"db.postgres.describe","operationId":op.id}))
            .ok
    );
    assert_eq!(
        f.invoke(take.clone()).result.unwrap(),
        json!({"action":"workspace.build","operationId":op.id,
        "recipe":"python-bytecode","exitCode":1})
    );
    assert!(!f.invoke(take).ok);
    let history = f.command(json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["exitCode"], 1);
    assert_eq!(history["items"][0]["state"], "consumed");
    assert!(!history.to_string().contains(INPUT));
    assert!(!history.to_string().contains(&"a".repeat(40)));
    let store = f.owner.store_guard().unwrap();
    assert!(
        store
            .conn
            .execute("UPDATE workspace_jobs SET exit_code=0", [])
            .is_err()
    );
    assert!(
        store
            .conn
            .execute("UPDATE workspace_jobs SET recipe='node-tests'", [])
            .is_err()
    );
    assert!(
        sessions::receipts::history(&store, &f.task)
            .unwrap()
            .is_empty()
    );
}

#[path = "project_flows.rs"]
mod project;

#[path = "hosted.rs"]
mod hosted;

#[path = "language_flows.rs"]
mod language;

#[path = "header_flows.rs"]
mod header_flows;

#[path = "debug_flows.rs"]
mod debug_flows;
#[path = "include_graph_flows.rs"]
mod include_graph_flows;
#[path = "selected_list_flows.rs"]
mod selected_list_flows;
