//! Synthetic configuration files and isolated ledgers. No Git or worker
//! is executed by this suite. The hosted test exercises actual publication.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
use std::{fs, io::Write};
pub(super) const NAME: &str = "local.sample";
pub(super) const SECOND: &str = "other.example";
pub(super) const TEXT: &str = "safe-config";
const RAW: &str = r#"{"copyIgnored":["local.sample","other.example"],"setup":[]}"#;

pub(super) fn put(root: &Path, name: &str, body: &str) {
    let parent = ScopedRoot::new_exact_unix(root).unwrap();
    let mut file = parent.create(name).unwrap();
    file.write_all(body.as_bytes()).unwrap();
}

pub(super) struct Fixture {
    pub(super) owner: Arc<OrchestrationService>,
    pub(super) plan: Plan,
    pub(super) item: Review,
    args: Value,
    _dir: tempfile::TempDir,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("project");
        let profile = base.join("profile");
        fs::create_dir_all(root.join(".git")).unwrap();
        put(&root, NAME, TEXT);
        put(&root, SECOND, "other text");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        let owner = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
        let subscription = owner.subscribe("main").unwrap().subscription_id;
        let now = now_ms();
        let commit = "a".repeat(40);
        let plan=owner.commit(|s|{
            let (run,_)=s.create_run("desktop-human",&CreateRunParams{
                project_id:root.to_str().unwrap().to_owned(),base_ref:"main".into(),objective:"example".into(),
                lead_agent:"Codex".into(),policy_ref:None,
            },now)?;
            s.conn.execute("UPDATE runs SET pinned_repo_root=project_id,pinned_base_commit=?1 WHERE id=?2",params![commit,run]).unwrap();
            let mut ids=Vec::<String>::new();
            for phase in ["analyze","implement","verify"]{
                let (task,_,_)=s.create_task(&CreateTaskParams{
                    run_id:run.clone(),title:phase.into(),agent_id:"Codex".into(),parent_task_id:None,
                    depends_on:ids.last().cloned().into_iter().collect(),requested_scope:vec!["worktree:read".into(),"worktree:write".into()],
                    branch:Some(format!("task/{run}/{phase}")),
                    spec:json!({"phase":phase,"planOnly":true,"projectId":root,"objective":"example","baseRef":"main","pinnedBaseCommit":commit})
                },now)?;
                ids.push(task);
            }
            Plan::pending(s,&run,&ids[0])
        }).unwrap();
        let (cfg, digest) = parse_and_validate_worktree_config(RAW).unwrap();
        let catalog = Catalog::from_config(
            cfg,
            digest,
            source::dir_id(&root).unwrap(),
            source::dir_id(&root.join(".git")).unwrap(),
        )
        .unwrap();
        let epoch = owner.vault_epoch();
        let manifest = hash(&(
            POLICY,
            &plan,
            &catalog,
            owner.instance_id(),
            &subscription,
            epoch,
        ))
        .unwrap();
        let selected = source::read(&root, NAME, epoch).unwrap().0;
        let token = Uuid::new_v4().to_string();
        let args = json!({"decision":"approve","runId":plan.run,"expectedProjectId":root,
            "expectedBaseRef":"main","approvedScope":["worktree:read"],
            "worktreeInput":{"review":token,"taskId":plan.task,"manifest":manifest,"index":0,
                "sha256":selected.sha256,"confirmed":true,"public":true}});
        let item = Review {
            plan: plan.clone(),
            catalog,
            manifest,
            index: 0,
            selected,
            generated: None,
            started: now_ms(),
            since: Instant::now(),
            instance: owner.instance_id().into(),
            owner: Arc::downgrade(&owner),
            subscription,
            epoch,
        };
        owner
            .worktree_inputs
            .publish(reference(&token).unwrap(), item.clone())
            .unwrap();
        Self {
            owner,
            plan,
            item,
            args,
            _dir: dir,
        }
    }
    fn decide(&self, actor: &AuthenticatedPrincipal, params: &Value) -> Result<Value> {
        self.owner.commit_admitted(COMMAND, self.item.epoch, |s| {
            decide(
                s,
                actor,
                params,
                &params["worktreeInput"],
                Writer {
                    entries: &self.owner.worktree_inputs,
                    instance: self.owner.instance_id(),
                    epoch: self.owner.vault_epoch(),
                },
                now_ms(),
            )
        })
    }
    pub(super) fn submit(&self) -> Result<Value> {
        self.decide(
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            &self.args,
        )
    }
    pub(super) fn set(&self, sql: &str) {
        self.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap();
    }
    pub(super) fn claim(&self) -> (ClaimedDispatch, String, PathBuf) {
        let at = delivery::approval(&self.owner.store_guard().unwrap(), &self.plan.task)
            .unwrap()
            .unwrap()
            .at;
        self.owner.commit(|s|{
            s.conn.execute("UPDATE tasks SET requested_scope_json=?1,
                spec_json=json_set(spec_json,'$.planOnly',json('false'),'$.approvedBy','desktop-human','$.approvedAtMs',?2),revision=revision+1",
                params![json!(["worktree:read"]).to_string(),at]).unwrap();
            let claim=s.claim_next(now_ms())?.unwrap();
            assert_eq!(claim.task_id,self.plan.task);
            let id=format!("wt-{}",claim.dispatch_id);
            let path=self._dir.path().canonicalize().unwrap().join("checkouts").join(&claim.run_id).join(&claim.dispatch_id);
            fs::create_dir_all(path.join(".taomni")).unwrap();
            put(&path,CONFIG,RAW);
            s.conn.execute("INSERT INTO worktrees(id,task_id,run_id,repo_root,worktree_path,base_commit,branch,
                owner_dispatch_id,setup_digest,created_at) VALUES(?1,?2,?3,?4,?5,?6,'taomni/attempt',?7,?8,?9)",
                params![id,claim.task_id,claim.run_id,self.plan.root.to_str(),path.to_str(),self.plan.commit,
                claim.dispatch_id,self.item.catalog.config,now_ms()]).unwrap();
            Ok((claim,id,path))
        }).unwrap()
    }
}

#[test]
fn r676_selection_rejects_mixed_or_foreign_requests_before_reading_any_bytes() {
    let base = json!({"generation":"g","subscriptionId":"id","runId":"run","taskId":"task","revision":"1",
        "input":{"type":"read","manifest":"hash","index":0,"confirmed":true}});
    assert!(serde_json::from_value::<Request>(base.clone()).is_ok());
    for key in [
        "task",
        "path",
        "file",
        "scope",
        "dispatchId",
        "action",
        "lease",
        "command",
        "setup",
        "program",
        "body",
        "root",
    ] {
        let mut raw = base.clone();
        raw[key] = json!("other");
        assert!(serde_json::from_value::<Request>(raw).is_err());
        let mut raw = base.clone();
        raw["input"][key] = json!("other");
        assert!(serde_json::from_value::<Request>(raw).is_err());
        let mut raw = base.clone();
        raw["input"] = json!({"type":"list"});
        assert!(serde_json::from_value::<Request>(raw.clone()).is_ok());
        raw["input"][key] = json!("other");
        assert!(serde_json::from_value::<Request>(raw).is_err());
    }
}

#[test]
fn r676_root_manifest_keeps_only_public_samples_rejects_aliases_and_never_runs_setup() {
    let config = |names: Vec<&str>| {
        Catalog::from_config(
            WorktreeConfig {
                setup: vec![],
                copy_ignored: names.into_iter().map(String::from).collect(),
            },
            "config".into(),
            "root".into(),
            "git".into(),
        )
    };
    let safe = config(vec![
        NAME,
        SECOND,
        ".env.example",
        "profile.sample",
        "privateKey.example",
        "src/local.sample",
        "partial.txt",
        "../../other.sample",
        "test.public.txt",
        "../.git",
        "cookie.sample",
        "Name.EXAMPLE",
        "api-key.sample",
        "auth.sample",
        "id_rsa.sample",
        "aux.sample",
    ])
    .unwrap();
    assert_eq!(safe.names, [NAME, SECOND, "test.public.txt"]);
    assert!(config(vec![NAME, NAME]).is_err());
    assert!(config(vec![NAME, "Local.sample"]).is_err());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    assert!(configuration(&root).unwrap().is_none());
    fs::create_dir(root.join(".taomni")).unwrap();
    put(
        &root,
        CONFIG,
        r#"{"setup":[{"program":"echo","args":["hi"],"relativeCwd":"."}],"copyIgnored":["local.sample"]}"#,
    );
    let (requested, _) = configuration(&root).unwrap().unwrap();
    assert_eq!(requested.setup.len(), 1);
    assert!(!root.join(NAME).exists());
    fs::write(root.join(CONFIG), " ".repeat(65537)).unwrap();
    assert!(configuration(&root).is_err());
}

#[test]
fn r676_body_restrictions_and_pinned_regular_file_exclude_links_control_text_and_equal_replacements()
 {
    let f = Fixture::new();
    let root = &f.plan.root;
    let actual = root.join(NAME);
    let read = || source::read(root, NAME, 0);
    for denied in [
        "token=abc",
        "password: value",
        "not\u{202e}visible",
        "ab\0c",
        "https://example.invalid",
        "user@example.org",
        "one\rtwo",
        "",
        &"x".repeat(source::LIMIT + 1),
    ] {
        fs::write(&actual, denied).unwrap();
        assert!(read().is_err());
    }
    fs::write(&actual, TEXT).unwrap();
    let previous = root.join("older");
    fs::rename(&actual, &previous).unwrap();
    std::os::unix::fs::symlink(&previous, &actual).unwrap();
    assert!(read().is_err());
    fs::remove_file(&actual).unwrap();
    fs::hard_link(&previous, &actual).unwrap();
    assert!(read().is_err());
    fs::remove_file(&actual).unwrap();
    put(root, NAME, TEXT);
    assert_eq!(read().unwrap().0.sha256, f.item.selected.sha256);
    assert!(f.submit().is_err());
    assert_eq!(fs::read_to_string(previous).unwrap(), TEXT);
}

#[test]
fn r676_review_confirms_one_unchanged_source_and_public_disclosure_with_the_exact_owner() {
    let f = Fixture::new();
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    for patch in [
        json!({"index":1}),
        json!({"public":false}),
        json!({"confirmed":false}),
        json!({"manifest":"a".repeat(64)}),
        json!({"taskId":"other"}),
        json!({"sha256":"b".repeat(64)}),
        json!({"review":"abc"}),
        json!({"name":SECOND}),
    ] {
        let mut request = f.args.clone();
        request["worktreeInput"]
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(f.decide(&human, &request).is_err());
    }
    for patch in [
        json!({"runId":"other"}),
        json!({"expectedBaseRef":"other"}),
        json!({"decision":"cancel"}),
        json!({"expectedProjectId":"other"}),
        json!({"approvedScope":["worktree:read","worktree:write"]}),
        json!({"delegateReview":"other"}),
        json!({"acpDocumentReview":null}),
    ] {
        let mut request = f.args.clone();
        request
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(f.decide(&human, &request).is_err());
    }
    for kind in [
        "desktop", "device", "subject", "dispatch", "audience", "epoch", "run",
    ] {
        let mut other = human.clone();
        match kind {
            "device" => other.device_id = None,
            "run" => other.run_id = Some(f.plan.run.clone()),
            "dispatch" => other.dispatch_id = Some("d".into()),
            "desktop" => other.channel = "desktop:second".into(),
            "subject" => other.subject = "unknown".into(),
            "epoch" => other.epoch = Some(1),
            "audience" => other.audience = "cli".into(),
            _ => unreachable!(),
        }
        assert!(f.decide(&other, &f.args).is_err());
    }
    let grant = f.submit().unwrap();
    assert_eq!(grant["status"], "approved");
    assert_eq!(grant["copied"], false);
    assert_eq!(grant["manifest"], f.item.manifest);
    assert_eq!(grant["sha256"], f.item.selected.sha256);
    assert!(f.submit().is_err());
    let s = f.owner.store_guard().unwrap();
    let raw: String = s
        .conn
        .query_row(
            "SELECT group_concat(value_json) FROM settings WHERE key GLOB 'worktree.input.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let audit: String = s
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy=?1",
            [POLICY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, audit);
    for secret in [
        TEXT,
        NAME,
        SECOND,
        f.args["worktreeInput"]["review"].as_str().unwrap(),
        f.plan.root.to_str().unwrap(),
    ] {
        assert!(!raw.contains(secret));
        assert!(!grant.to_string().contains(secret));
    }
}

#[test]
fn r676_dismissal_expired_preview_subscription_replacement_or_vault_lock_revokes_the_review() {
    for reason in [
        "dismiss",
        "time",
        "subscription",
        "vault",
        "generation",
        "revision",
        "other",
        "source",
    ] {
        let f = Fixture::new();
        let token = f.args["worktreeInput"]["review"].as_str().unwrap();
        let id = reference(token).unwrap();
        match reason{
            "dismiss"=>{
                let request=Request{generation:"g".into(),subscription_id:f.item.subscription.clone(),run_id:f.plan.run.clone(),
                    task_id:f.plan.task.clone(),revision:f.plan.revision.to_string(),input:Action::Dismiss{review:token.into()}};
                assert_eq!(request.run(&f.owner,f.item.epoch).unwrap()["result"]["status"],"dismissed");
                assert!(request.run(&f.owner,f.item.epoch).is_err());
            },
            "time"=>f.owner.worktree_inputs.0.lock().unwrap().get_mut(&id).unwrap().started-=TTL,
            "subscription"=>{assert!(f.owner.unsubscribe_window(&f.item.subscription,"main"));},
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();f.owner.on_vault_unlocked();},
            "generation"=>f.owner.worktree_inputs.0.lock().unwrap().get_mut(&id).unwrap().plan.generation="other".into(),
            "revision"=>f.set("UPDATE tasks SET revision=revision+1"),
            "other"=>f.set("UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"model.request\"]' WHERE state='pending'"),
            "source"=>fs::write(f.plan.root.join(NAME),"new-content").unwrap(),
            _=>unreachable!(),
        }
        assert!(f.submit().is_err(), "{reason}");
        assert!(
            delivery::approval(&f.owner.store_guard().unwrap(), &f.plan.task)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn r676_failed_audit_rolls_back_both_documents_and_export_never_restores_an_owner_approval() {
    let f = Fixture::new();
    f.set(
        "CREATE TEMP TRIGGER stop_input BEFORE INSERT ON audit_log
          WHEN NEW.policy='worktree.input.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;",
    );
    assert!(f.submit().is_err());
    assert!(
        delivery::approval(&f.owner.store_guard().unwrap(), &f.plan.task)
            .unwrap()
            .is_none()
    );
    f.set("DROP TRIGGER stop_input");
    f.submit().unwrap();
    let backup = f._dir.path().join("backups/agent.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let db = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'worktree.input.v1.*'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    f.set("DELETE FROM settings WHERE key GLOB 'worktree.input.v1.approved.*'");
    assert!(delivery::approval(&f.owner.store_guard().unwrap(), &f.plan.task).is_err());
}

#[test]
fn r676_launch_preserves_the_instance_across_a_subscription_refresh_and_checks_the_real_grant() {
    let f = Fixture::new();
    f.submit().unwrap();
    let (claim, id, _) = f.claim();
    assert!(f.owner.unsubscribe_window(&f.item.subscription, "main"));
    assert!(f.item.current(&f.owner, now_ms()).is_err());
    f.item.authority(&f.owner, now_ms()).unwrap();
    let active = || {
        let s = f.owner.store_guard().unwrap();
        let approval = delivery::approval(&s, &f.plan.task).unwrap().unwrap();
        f.plan
            .active(&s, &claim.dispatch_id, &id, approval.at, now_ms())
    };
    assert!(active().is_ok());
    f.set("UPDATE grants SET revoked_at=1");
    assert!(active().is_err());
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(f.item.authority(&f.owner, now_ms()).is_err());
    assert!(f.owner.worktree_inputs.0.lock().unwrap().is_empty());
}

#[test]
fn r676_the_copy_is_never_inherited_by_a_retry_foreign_dispatch_or_altered_plan() {
    for sql in [
        "UPDATE grants SET actions_json='[]'",
        "UPDATE grants SET destinations_json='[]'",
        "UPDATE grants SET resource_version='other'",
        "UPDATE dispatches SET attempt_seq=2",
        "UPDATE dispatches SET epoch=2",
        "UPDATE dispatches SET state='active'",
        "UPDATE dispatches SET submission='sent_unobserved'",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE tasks SET requested_scope_json='[\"worktree:write\"]'",
        "UPDATE runs SET coordinator_principal='other'",
        "UPDATE tasks SET role='coordinator'",
        "UPDATE worktrees SET quarantined=1",
        "UPDATE runs SET base_ref='other'",
    ] {
        let f = Fixture::new();
        f.submit().unwrap();
        let (claim, id, _) = f.claim();
        f.set(sql);
        let s = f.owner.store_guard().unwrap();
        let approval = delivery::approval(&s, &f.plan.task).unwrap().unwrap();
        assert!(
            f.plan
                .active(&s, &claim.dispatch_id, &id, approval.at, now_ms())
                .is_err(),
            "{sql}"
        );
    }
}

#[path = "hosted.rs"]
mod hosted;
