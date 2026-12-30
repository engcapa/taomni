use super::*;
use crate::orchestration::{
    file_stat::limit as control, ipc::ProxyLease, store::snapshot::temporary,
};
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    sync::Arc,
};
use uuid::Uuid;

#[path = "edges.rs"]
mod edges;
#[cfg(target_os = "linux")]
#[path = "hosted.rs"]
mod hosted;

fn directory(path: &std::path::Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn sample(path: &std::path::Path) {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap()
        .write_all(b"private-body")
        .unwrap();
}

struct Data {
    profile: tempfile::TempDir,
    root: PathBuf,
    service: Arc<OrchestrationService>,
    lease: ProxyLease,
    worker: AuthenticatedPrincipal,
    human: AuthenticatedPrincipal,
    base: Value,
}

impl Data {
    fn new() -> Self {
        let profile = temporary(&std::env::temp_dir(), "directory-fixture-").unwrap();
        let root = profile.path().canonicalize().unwrap().join("worktree");
        directory(&root);
        let docs = root.join("manual");
        directory(&docs);
        sample(&docs.join("release-note.txt"));
        sample(&docs.join("credentials.json"));
        directory(&docs.join("outside"));
        sample(&docs.join("outside/chapter.txt"));
        directory(&root.join("empty"));
        let service = Arc::new(OrchestrationService::open_persistent(profile.path(), "g").unwrap());
        let claim=service.commit(|s|{
            let (run,task)=approved_list_plan(s,now_ms())?;
            let claim=s.claim_next(now_ms())?.unwrap();
            assert_eq!(claim.task_id,task);
            s.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
            s.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                 VALUES(?1,?2,?3,?4,?4,'taomni/read','0123456789abcdef0123456789abcdef01234567',?5,?6)",
                params![claim_id(&claim.dispatch_id),run,task,root.to_str().unwrap(),claim.dispatch_id,now_ms()]
            ).unwrap();
            Ok(claim)
        }).unwrap();
        let lease = service
            .leases
            .issue(
                format!("worker:{}", claim.task_id),
                PrincipalRole::Worker,
                "g",
                service.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let worker = service
            .leases
            .verify(
                &lease.token,
                "g",
                service.instance_id(),
                "cli",
                Some(lease.epoch),
                now_ms(),
            )
            .unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let snapshot = service.subscribe("main").unwrap();
        assert!(snapshot.capabilities.iter().any(|c| c == "fs.limitListing"));
        let task = snapshot
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == claim.task_id)
            .unwrap();
        let base = json!({"generation":"g","subscriptionId":snapshot.subscription_id,"runId":claim.run_id,
            "taskId":claim.task_id,"dispatchId":claim.dispatch_id,"revision":task["revision"]});
        Self {
            profile,
            root,
            service,
            lease,
            worker,
            human,
            base,
        }
    }

    fn list(&self, human: bool, path: &str) -> OrchestrationResponse {
        let params = if human {
            json!({"action":LIST,"runId":self.base["runId"],"taskId":self.base["taskId"],
            "dispatchId":self.base["dispatchId"],"path":path})
        } else {
            query(path)
        };
        self.service.execute(
            if human { &self.human } else { &self.worker },
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                command: "domain.execute".into(),
                request_id: Uuid::new_v4().to_string(),
                params,
            },
        )
    }

    fn scope(&self, path: &str) -> Value {
        let view = self.list(true, path).result.unwrap();
        json!({"type":"restrict","path":path,"entries":view["entries"],"cursor":view["review"]})
    }

    fn envelope(&self, command: Value) -> Value {
        let mut input = self.base.clone();
        input["directoryScope"] = command;
        input
    }

    async fn call(&self, command: Value) -> Result<Value, OrchestrationError> {
        control::execute(
            self.service.clone(),
            "main",
            serde_json::from_value(self.envelope(command)).unwrap(),
        )
        .await
    }

    async fn status(&self) -> Value {
        let value = self.call(json!({"type":"status"})).await.unwrap();
        assert_eq!(value.as_object().unwrap().len(), 12);
        self.redacted(&value);
        value
    }

    async fn prepare(&self, choice: Value) -> Value {
        let prior = self.status().await;
        let view = self
            .call(json!({"type":"review","receipt":prior["receipt"],"choice":choice}))
            .await
            .unwrap();
        self.redacted(&view);
        assert_eq!(view["action"], choice["type"]);
        assert_eq!(view["previous"], prior["receipt"]);
        assert_eq!(view["phase"], "review");
        assert_eq!(view.as_object().unwrap().len(), 12);
        assert!(view["expiresAtMs"].as_i64().unwrap() <= now_ms() + 60000);
        json!({"type":"apply","receipt":prior["receipt"],"choice":choice,
            "review":view["review"],"confirmed":true})
    }

    async fn decide(&self, choice: Value) -> Value {
        let apply = self.prepare(choice).await;
        let reply = self.call(apply.clone()).await.unwrap();
        assert_eq!(reply["phase"], "committed");
        assert_eq!(reply.as_object().unwrap().len(), 13);
        assert_eq!(reply["review"], apply["review"]);
        assert_eq!(reply["previous"], apply["receipt"]);
        assert_ne!(reply["receipt"], apply["receipt"]);
        assert_eq!(self.status().await["receipt"], reply["receipt"]);
        self.redacted(&reply);
        reply
    }

    fn redacted(&self, data: &Value) {
        let text = data.to_string();
        for item in [
            "manual",
            "outside",
            "release-note.txt",
            "credentials.json",
            "private-body",
            self.root.to_str().unwrap(),
            self.lease.token.as_str(),
        ] {
            assert!(!text.contains(item));
        }
    }

    fn mutate(&self, sql: &str) {
        self.service
            .with_store(|s| {
                s.conn.execute_batch(sql).unwrap();
                Ok(())
            })
            .unwrap();
    }

    fn replace_lease(&self) {
        self.service
            .leases
            .issue(
                &self.worker.subject,
                PrincipalRole::Worker,
                "g",
                self.service.instance_id(),
                self.worker.run_id.clone(),
                self.worker.dispatch_id.clone(),
                self.worker.epoch.unwrap(),
                "cli",
                now_ms(),
            )
            .unwrap();
    }

    fn revoke(&self) -> usize {
        self.service
            .leases
            .revoke_for_dispatch(self.worker.dispatch_id.as_deref().unwrap())
    }
}

fn claim_id(id: &str) -> String {
    format!("fixture-{id}")
}
fn withdraw() -> Value {
    json!({"type":"withdraw"})
}

#[tokio::test]
async fn r986_one_complete_directory_snapshot_replaces_the_broad_listing_for_both_callers() {
    let f = Data::new();
    let before = f.status().await;
    assert_eq!(before["mode"], "plan");
    assert_eq!(before["canRestrict"], true);
    let original = f.list(false, "manual").result.unwrap();
    assert!(f.list(false, ".").ok && f.list(true, "manual/outside").ok);
    let result = f.decide(f.scope("manual")).await;
    assert_eq!(result["entries"], 2);
    let status = f.status().await;
    assert_eq!(status["mode"], "restricted");
    assert_eq!(status["canRestrict"], false);
    assert_eq!(status["entries"], 2);
    for who in [true, false] {
        for path in [
            ".",
            "empty",
            "manual/outside",
            "manual/",
            "manual/../manual",
        ] {
            assert!(!f.list(who, path).ok);
        }
        let view = f.list(who, "manual").result.unwrap();
        assert_eq!(view["entries"], original["entries"]);
        assert_ne!(view["review"], original["review"]);
        assert!(!view.to_string().contains("private-body"));
        assert!(!view.to_string().contains("credentials.json"));
    }
    assert!(
        f.call(json!({"type":"review","receipt":status["receipt"],"choice":f.scope("manual")}))
            .await
            .is_err()
    );
    f.decide(withdraw()).await;
    assert_eq!(f.status().await["mode"], "withdrawn");
    assert!(!f.list(true, "manual").ok && !f.list(false, "manual").ok);
    assert!(
        f.call(json!({"type":"review","receipt":status["receipt"],"choice":withdraw()}))
            .await
            .is_err()
    );
    assert_eq!(
        fs::read(f.root.join("manual/release-note.txt")).unwrap(),
        b"private-body"
    );
}

#[tokio::test]
async fn r986_rejection_and_exact_dismissal_never_change_the_existing_permission() {
    let f = Data::new();
    let open = f.status().await;
    let first = f.prepare(f.scope("manual")).await;
    let second = f.prepare(withdraw()).await;
    assert!(f.call(first.clone()).await.is_err());
    assert!(
        f.call(json!({"type":"dismiss","review":first["review"]}))
            .await
            .is_err()
    );
    let dismissed = f
        .call(json!({"type":"dismiss","review":second["review"]}))
        .await
        .unwrap();
    assert_eq!(dismissed["phase"], "dismissed");
    assert_eq!(dismissed["review"], second["review"]);
    assert_eq!(dismissed.as_object().unwrap().len(), 8);
    assert!(f.call(second).await.is_err());
    let mut no = f.prepare(withdraw()).await;
    no["confirmed"] = json!(false);
    assert!(f.call(no).await.is_err());
    assert_eq!(f.status().await, open);
    assert!(f.list(false, ".").ok);
}

#[tokio::test]
async fn r986_empty_and_thirty_two_visible_entries_are_valid_but_a_partial_or_later_page_is_not() {
    for size in [0, 32, 33] {
        let f = Data::new();
        for i in 0..size {
            sample(&f.root.join("empty").join(format!("file-{i:02}")));
        }
        let choice = f.scope("empty");
        let baseline = f.status().await;
        if size < 33 {
            assert_eq!(f.decide(choice).await["entries"], size);
            assert!(f.list(false, "empty").ok);
        } else {
            let first = f.list(true, "empty").result.unwrap();
            assert_eq!(first["nextOffset"], 32);
            assert!(
                f.call(json!({"type":"review","receipt":baseline["receipt"],"choice":choice}))
                    .await
                    .is_err()
            );
            let request = page(
                &json!({"action":LIST,"runId":f.base["runId"],"taskId":f.base["taskId"],
                "dispatchId":f.base["dispatchId"],"path":"empty"}),
                &first,
            );
            let out = f
                .service
                .execute(
                    &f.human,
                    OrchestrationRequest {
                        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                        command: "domain.execute".into(),
                        request_id: "second".into(),
                        params: request,
                    },
                )
                .result
                .unwrap();
            let tail = json!({"type":"restrict","path":"empty","entries":out["entries"],"cursor":out["review"]});
            assert!(
                f.call(json!({"type":"review","receipt":baseline["receipt"],"choice":tail}))
                    .await
                    .is_err()
            );
            assert_eq!(f.status().await, baseline);
            f.decide(withdraw()).await;
            assert!(!f.list(false, "empty").ok);
        }
    }
}

#[tokio::test]
async fn r986_changed_names_replacements_and_aliases_disallow_confirmation_and_release() {
    let f = Data::new();
    let permit = f.prepare(f.scope("manual")).await;
    let docs = f.root.join("manual");
    fs::rename(&docs, f.root.join("old")).unwrap();
    directory(&docs);
    sample(&docs.join("release-note.txt"));
    directory(&docs.join("outside"));
    assert!(f.call(permit).await.is_err());
    assert_eq!(f.status().await["mode"], "plan");
    f.decide(f.scope("manual")).await;
    assert!(f.list(false, "manual").ok);
    let item = docs.join("release-note.txt");
    fs::rename(&item, docs.join("prior.txt")).unwrap();
    sample(&item);
    fs::remove_file(docs.join("prior.txt")).unwrap();
    assert!(!f.list(false, "manual").ok && !f.list(true, "manual").ok);
    fs::rename(&docs, f.root.join("moved")).unwrap();
    symlink(f.root.join("moved"), &docs).unwrap();
    assert!(!f.list(false, "manual").ok);
    f.decide(withdraw()).await;
    assert_eq!(f.status().await["mode"], "withdrawn");
}

#[tokio::test]
async fn r986_wrong_worker_duplicate_lease_and_same_epoch_renewal_cannot_inherit_access() {
    let f = Data::new();
    let old = f.prepare(f.scope("manual")).await;
    f.replace_lease();
    assert_eq!(f.status().await["canRestrict"], false);
    assert!(f.call(old).await.is_err());
    assert_eq!(f.revoke(), 2);
    f.replace_lease();
    f.decide(f.scope("manual")).await;
    let mut forged = f.worker.clone();
    forged.subject = "worker:other".into();
    let denied = f.service.execute(
        &forged,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            command: "domain.execute".into(),
            request_id: "wrong".into(),
            params: query("manual"),
        },
    );
    assert!(!denied.ok);
    assert_eq!(f.revoke(), 1);
    f.replace_lease();
    assert!(!f.list(false, "manual").ok && !f.list(true, "manual").ok);
    f.decide(withdraw()).await;
    assert_eq!(f.status().await["mode"], "withdrawn");
}
