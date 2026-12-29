use super::*;
use crate::orchestration::contract::{
    CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use crate::orchestration::service::OrchestrationService;
use crate::orchestration::store::now_ms;
use std::fs;
use std::os::unix::fs::symlink;
use std::sync::Arc;

const BASE: &str = "0123456789abcdef0123456789abcdef01234567";
const HEAD: &str = "123456789abcdef0123456789abcdef012345678";
const BRANCH: &str = "taomni/attempt/test";

struct Fixture {
    _dir: tempfile::TempDir,
    service: Arc<OrchestrationService>,
    human: AuthenticatedPrincipal,
    worker: AuthenticatedPrincipal,
    run: String,
    task: String,
    dispatch: String,
    repo: PathBuf,
    tree: PathBuf,
}
impl Fixture {
    fn claim(dir: tempfile::TempDir, repo: PathBuf, tree: PathBuf) -> Self {
        let service = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let (run, task, dispatch) = service
            .commit(|s| {
                let (run, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "branch".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                let (task, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: run.clone(),
                        title: "task".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({}),
                        requested_scope: vec!["git.branch".into()],
                        branch: None,
                    },
                    now_ms(),
                )?;
                let claim = s.claim_next(now_ms())?.unwrap();
                s.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
                Ok((run, task, claim.dispatch_id))
            })
            .unwrap();
        let worker = AuthenticatedPrincipal {
            subject: "worker".into(),
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(dispatch.clone()),
            epoch: Some(1),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        Self {
            _dir: dir,
            service,
            human,
            worker,
            run,
            task,
            dispatch,
            repo,
            tree,
        }
    }
    fn metadata() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let repo = root.join("repo");
        let tree = root.join("wt");
        let common = repo.join(".git");
        let local = common.join("worktrees/wt");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(common.join("refs/heads/taomni/attempt")).unwrap();
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", local.display())).unwrap();
        fs::write(
            local.join("gitdir"),
            format!("{}\n", tree.join(".git").display()),
        )
        .unwrap();
        fs::write(local.join("commondir"), "../..\n").unwrap();
        fs::write(local.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap();
        fs::write(common.join("refs/heads").join(BRANCH), format!("{BASE}\n")).unwrap();
        (dir, repo, tree)
    }
    fn fake_metadata() -> Self {
        let (dir, repo, tree) = Self::metadata();
        let fixture = Self::claim(dir, repo, tree);
        fixture.register(BRANCH, BASE);
        fixture
    }
    fn register(&self, branch: &str, base: &str) {
        self.service.commit(|s|{
            s.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                 VALUES('wt',?1,?2,?3,?4,?5,?6,?7,?8)",
                 params![self.run,self.task,self.repo.to_str().unwrap(),self.tree.to_str().unwrap(),
                    branch,base,self.dispatch,now_ms()]
            ).map_err(|e|store_err("fixture worktree",e))?;
            Ok(())
        }).unwrap();
    }
    fn call(
        &self,
        caller: &AuthenticatedPrincipal,
        id: &str,
        params: Value,
    ) -> crate::orchestration::contract::OrchestrationResponse {
        self.service.execute(
            caller,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                command: "domain.execute".into(),
                request_id: id.into(),
                params,
            },
        )
    }
    fn human_params(&self) -> Value {
        json!({"action":"git.branch","runId":self.run,"taskId":self.task,"dispatchId":self.dispatch})
    }
    fn loose(&self) -> PathBuf {
        self.repo.join(".git/refs/heads").join(BRANCH)
    }
}

#[test]
fn git_branch_reads_actual_owned_ref_and_denies_wrong_target_revocation_and_replay() {
    let f = Fixture::fake_metadata();
    let p = json!({"action":"git.branch"});
    let first = f.call(&f.worker, "worker", p.clone());
    assert!(first.ok, "{first:?}");
    assert_eq!(first.result.unwrap()["headOid"], BASE);
    assert!(
        !f.call(&f.worker, "worker", p.clone()).ok,
        "reads require fresh request IDs"
    );
    assert!(
        !f.call(
            &f.worker,
            "cross",
            json!({"action":"git.branch","dispatchId":"other"})
        )
        .ok
    );
    assert!(
        !f.call(
            &f.worker,
            "path",
            json!({"action":"git.branch","repoRoot":f.repo})
        )
        .ok
    );
    assert!(!f.call(&f.human, "human-missing-target", p.clone()).ok);
    fs::remove_file(f.loose()).unwrap();
    fs::write(
        f.repo.join(".git/packed-refs"),
        format!("# pack-refs with: peeled fully-peeled sorted\n{HEAD} refs/heads/{BRANCH}\n"),
    )
    .unwrap();
    let read = f.call(&f.human, "main", f.human_params());
    assert!(read.ok, "{read:?}");
    let result = read.result.unwrap();
    assert_eq!(result["headOid"], HEAD);
    assert_eq!(result["headMatchesBase"], false);
    f.service
        .commit(|s| {
            s.conn
                .execute("UPDATE runs SET state='frozen' WHERE id=?1", [&f.run])
                .map_err(|e| store_err("freeze fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.human, "frozen-target", f.human_params()).ok);
    assert!(!f.call(&f.worker, "frozen-worker", p.clone()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute("UPDATE runs SET state='archived' WHERE id=?1", [&f.run])
                .map_err(|e| store_err("archive fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.human, "archived-target", f.human_params()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute("UPDATE runs SET state='active' WHERE id=?1", [&f.run])
                .map_err(|e| store_err("restore fixture", e))?;
            s.conn
                .execute(
                    "UPDATE grants SET actions_json='[]' WHERE dispatch_id=?1",
                    [&f.dispatch],
                )
                .map_err(|e| store_err("narrow fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "missing-scope", p.clone()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET actions_json='[\"git.branch\"]' WHERE dispatch_id=?1",
                    [&f.dispatch],
                )
                .map_err(|e| store_err("restore fixture scope", e))?;
            Ok(())
        })
        .unwrap();
    assert!(
        !f.call(
            &f.worker,
            "other-ref",
            json!({"action":"git.branch","ref":"refs/heads/main"})
        )
        .ok
    );
    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?2 WHERE dispatch_id=?1",
                    params![f.dispatch, now_ms()],
                )
                .map_err(|e| store_err("revoke fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "revoked-worker", p).ok);
    assert!(!f.call(&f.human, "revoked-target", f.human_params()).ok);
}

#[test]
fn git_branch_denies_foreign_head_linked_metadata_and_quarantine() {
    let f = Fixture::fake_metadata();
    let local = f.repo.join(".git/worktrees/wt");
    fs::write(local.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    assert!(!f.call(&f.human, "wrong-branch", f.human_params()).ok);
    fs::write(local.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap();
    let outside = f._dir.path().join("outside");
    fs::write(&outside, format!("{HEAD}\n")).unwrap();
    fs::remove_file(f.loose()).unwrap();
    symlink(&outside, f.loose()).unwrap();
    assert!(!f.call(&f.human, "symlink", f.human_params()).ok);
    fs::remove_file(f.loose()).unwrap();
    fs::hard_link(&outside, f.loose()).unwrap();
    assert!(!f.call(&f.human, "hardlink", f.human_params()).ok);
    fs::remove_file(f.loose()).unwrap();
    fs::write(f.loose(), format!("{HEAD}\n")).unwrap();
    fs::write(
        f.tree.join(".git"),
        format!("gitdir: {}/{}\n", f.repo.display(), ".git"),
    )
    .unwrap();
    assert!(!f.call(&f.human, "wrong-gitdir", f.human_params()).ok);
    fs::write(
        f.tree.join(".git"),
        format!("gitdir: {}\n", local.display()),
    )
    .unwrap();
    fs::create_dir(f.repo.join(".git/reftable")).unwrap();
    assert!(!f.call(&f.human, "reftable", f.human_params()).ok);
    fs::remove_dir(f.repo.join(".git/reftable")).unwrap();
    f.service
        .commit(|s| {
            s.conn
                .execute("UPDATE worktrees SET quarantined=1", [])
                .map_err(|e| store_err("quarantine", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.human, "quarantined", f.human_params()).ok);
}

#[test]
#[ignore = "hosted real Git worktree verification; local unit fixtures above do not spawn processes"]
fn git_branch_real_linked_worktree() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    let tree = root.join("wt");
    fs::create_dir(&repo).unwrap();
    let git = |cwd: &Path, args: &[&str]| {
        let output = Command::new("git")
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    };
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Taomni QA"]);
    git(&repo, &["config", "user.email", "qa@taomni.invalid"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            BRANCH,
            tree.to_str().unwrap(),
            &base,
        ],
    );
    let f = Fixture::claim(dir, repo, tree);
    f.register(BRANCH, &base);
    let first = f.call(&f.worker, "actual", json!({"action":"git.branch"}));
    assert!(first.ok, "{first:?}");
    assert_eq!(first.result.unwrap()["headOid"], base);
    git(&f.tree, &["commit", "--allow-empty", "-qm", "new head"]);
    git(&f.repo, &["pack-refs", "--all", "--prune"]);
    let head = git(&f.tree, &["rev-parse", "HEAD"]);
    let actual = f.call(&f.human, "actual-packed", f.human_params());
    assert!(actual.ok, "{actual:?}");
    assert_eq!(actual.result.unwrap()["headOid"], head);
    assert_ne!(head, base);
}

#[path = "git_branch_list_tests.rs"]
mod list_tests;
