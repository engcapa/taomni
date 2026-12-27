//! Local, opt-in Git inspection. Never executes repository tasks, setup or hooks.
//! A private bare repo borrows objects read-only, so worktree metadata and checkouts
//! remain under our temporary directory, including on failure.
use super::contract::{ErrorCode, OrchestrationError, WorkerDoneParams, WorkerOutcome};
use super::scheduler::{ClaimedDispatch, store_err};
use super::service::OrchestrationService;
use super::store::now_ms;
use rusqlite::params;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn fail(key: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, key)
}

struct Inspection<'a> {
    service: &'a OrchestrationService,
    directory: tempfile::TempDir,
    source: PathBuf,
    objects: PathBuf,
    revision: String,
    vault_epoch: u64,
}

impl Inspection<'_> {
    fn git(
        &self,
        cwd: &Path,
        args: &[&str],
        dispatch: &str,
        capture: bool,
    ) -> Result<String, OrchestrationError> {
        super::command_authority::verify_live_mutation(
            self.service,
            "local.inspect",
            self.vault_epoch,
        )?;
        let mut cmd = Command::new("/usr/bin/git");
        cmd.env_clear()
            .current_dir(cwd)
            .process_group(0)
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.directory.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "submodule.recurse=false",
            ])
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        if cwd != self.source {
            cmd.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.objects);
        }
        let mut child = cmd.spawn().map_err(|_| fail("orch.error.gitMissing"))?;
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    if !capture {
                        return Ok(String::new());
                    }
                    let out = child
                        .wait_with_output()
                        .map_err(|_| fail("orch.error.gitOutput"))?;
                    return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
                }
                Ok(Some(_)) => return Err(fail("orch.error.gitCheckFailed")),
                Ok(None)
                    if Instant::now() < deadline
                        && super::command_authority::verify_live_mutation(
                            self.service,
                            "local.inspect",
                            self.vault_epoch,
                        )
                        .is_ok()
                        && (dispatch.is_empty() || self.service.inspection_active(dispatch)) =>
                {
                    std::thread::sleep(Duration::from_millis(35));
                }
                _ => {
                    // SAFETY: this unreaped child is the leader of the private group above.
                    unsafe {
                        libc::kill(-(child.id() as i32), libc::SIGKILL);
                    }
                    let _ = child.wait();
                    return Err(fail("orch.error.gitStopped"));
                }
            }
        }
    }

    fn check(
        &mut self,
        claim: &ClaimedDispatch,
        phase: &str,
    ) -> Result<String, OrchestrationError> {
        let id = &claim.dispatch_id;
        let root = self.directory.path();
        let oid = &self.revision;
        let checkout = root.join(id);
        let path = checkout
            .to_str()
            .ok_or_else(|| fail("orch.error.invalidPath"))?;
        // Pin the first successfully resolved revision before checkout. A retry
        // must never silently inspect a different commit after the ref moved.
        self.service.commit(|store| {
            super::command_authority::verify_live_mutation(self.service, "local.inspect", self.vault_epoch)?;
            let recorded = store.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                 SELECT d.worktree_id,t.run_id,t.id,?1,?2,t.branch,?3,d.id,?4
                 FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
                 WHERE d.id=?5 AND d.state='active' AND NOT EXISTS(
                     SELECT 1 FROM worktrees w WHERE w.run_id=t.run_id AND (w.base_commit!=?3 OR w.repo_root!=?1))",
                params![super::checkpoint_git::checked_path(&self.source)?,path,oid,now_ms(),id],
            ).map_err(|e|store_err("record checkout",e))?;
            if recorded != 1 {
                return Err(fail("orch.error.commitChanged"));
            }
            store.append_event(Some(&claim.run_id), id, claim.attempt_seq, "worktree.pinned",
                &serde_json::json!({"taskId":claim.task_id,"commit":oid}),now_ms())
                .map_err(|e|super::scheduler::store_msg_err(&e))?;
            Ok(())
        })?;
        self.git(
            root,
            &["worktree", "add", "--detach", "--quiet", path, oid],
            id,
            false,
        )?;
        let observed = self.git(&checkout, &["rev-parse", "HEAD"], id, true)?;
        if &observed != oid {
            return Err(fail("orch.error.commitChanged"));
        }
        let args: &[&str] = match phase {
            "analyze" => &["cat-file", "-e", "HEAD^{tree}"],
            "implement" => &["diff-index", "--cached", "--quiet", "HEAD", "--"],
            "verify" => &["diff-files", "--quiet", "--"],
            _ => return Err(fail("orch.error.invalidPhase")),
        };
        self.git(&checkout, args, id, false)?;
        Ok(format!("Git · {phase} · {}", &oid[..12]))
    }
}

impl OrchestrationService {
    fn inspection_active(&self, id: &str) -> bool {
        !self.is_frozen()
            && self
                .with_store(|s| {
                    s.conn
                        .query_row(
                            "SELECT state='active' FROM dispatches WHERE id=?1",
                            [id],
                            |row| row.get(0),
                        )
                        .map_err(|e| e.to_string())
                })
                .unwrap_or(false)
    }

    fn inspection(
        &self,
        source: &str,
        base: &str,
        epoch: u64,
    ) -> Result<Inspection<'_>, OrchestrationError> {
        super::command_authority::verify_live_mutation(self, "local.inspect", epoch)?;
        let path = Path::new(source);
        if !path.is_absolute()
            || source.contains(':')
            || source.len() > 4096
            || base.len() > 1024
            || base.is_empty()
            || base.starts_with('-')
            || !base
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"._-/".contains(&ch))
        {
            return Err(fail("orch.error.invalidPath"));
        }
        let source = path
            .canonicalize()
            .map_err(|_| fail("orch.error.invalidPath"))?;
        let objects = source.join(".git/objects");
        if !objects.is_dir()
            || objects.canonicalize().ok().as_ref() != Some(&objects)
            || objects.join("info/alternates").exists()
            || super::checkpoint_git::checked_path(&source)?.contains(':')
        {
            return Err(fail("orch.error.invalidPath"));
        }
        let directory = tempfile::Builder::new()
            .prefix("taomni-inspect-")
            .tempdir_in(
                self.data_dir()
                    .ok_or_else(|| fail("orch.error.runtimeUnavailable"))?,
            )
            .map_err(|_| fail("orch.error.worktree"))?;
        let mut job = Inspection {
            service: self,
            directory,
            source,
            objects,
            revision: String::new(),
            vault_epoch: epoch,
        };
        let revision = job.git(
            &job.source,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{base}^{{commit}}"),
            ],
            "",
            true,
        )?;
        if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(fail("orch.error.invalidCommit"));
        }
        job.revision = revision;
        Ok(job)
    }

    pub(crate) fn prepare_inspection(
        &self,
        params: &serde_json::Value,
        epoch: u64,
    ) -> Result<(String, String), OrchestrationError> {
        let project = params["projectId"].as_str().unwrap_or_default().trim();
        let base = params["baseRef"].as_str().unwrap_or_default().trim();
        let job = self.inspection(project, base, epoch)?;
        let root = job
            .source
            .to_str()
            .ok_or_else(|| fail("orch.error.invalidPath"))?;
        Ok((root.to_owned(), job.revision))
    }

    #[cfg(test)]
    pub(crate) fn inspect(&self, run: &str) -> Result<u64, OrchestrationError> {
        self.inspect_at_epoch(run, self.vault_epoch())
    }

    pub(crate) fn inspect_at_epoch(
        &self,
        run: &str,
        epoch: u64,
    ) -> Result<u64, OrchestrationError> {
        self.inspect_with_claim(run, epoch, |_| {})
    }

    fn inspect_with_claim(
        &self,
        run: &str,
        epoch: u64,
        after_claim: impl Fn(&ClaimedDispatch),
    ) -> Result<u64, OrchestrationError> {
        super::command_authority::verify_live_mutation(self, "local.inspect", epoch)?;
        let (source, base, root, pin) = self
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT r.project_id,r.base_ref,p.repo_root,p.base_commit FROM runs r
             JOIN inspection_pins p ON p.run_id=r.id
             WHERE r.id=?1 AND r.lead_agent='Taomni Built-in' AND r.state='active'",
                        [run],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, String>(3)?,
                            ))
                        },
                    )
                    .map_err(|e| e.to_string())
            })
            .map_err(|_| fail("orch.error.invalidRun"))?;
        let mut job = self.inspection(&source, &base, epoch)?;
        if job.revision != pin || job.source != Path::new(&root) {
            return Err(fail("orch.error.commitChanged"));
        }
        job.git(
            job.directory.path(),
            &["init", "--bare", "--template=", "-q"],
            "",
            false,
        )?;
        let mut last = None;
        for _ in 0..3 {
            if self.is_frozen() {
                return Err(fail("orch.error.runtimeUnavailable"));
            }
            let next=self.commit(|store|{
                super::command_authority::verify_live_mutation(self, "local.inspect", epoch)?;
                let Some(claim)=store.claim_in_run(now_ms(),Some(run))? else{return Ok(None)};
                let phase:String=store.conn.query_row("SELECT json_extract(spec_json,'$.phase') FROM tasks WHERE id=?1 AND agent_id='Taomni Built-in'",[&claim.task_id],|r|r.get(0))
                    .map_err(|e|store_err("inspection phase",e))?;
                store.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
                Ok(Some((claim,phase)))
            })?;
            let Some((claim, phase)) = next else { break };
            after_claim(&claim);
            let result = job.check(&claim, &phase);
            let seq=self.commit(|store|{
                let id=&claim.dispatch_id;
                let (state,revision):(String,i64)=store.conn.query_row(
                    "SELECT d.state,t.revision FROM tasks t JOIN dispatches d ON t.active_dispatch_id=d.id WHERE d.id=?1",
                    [id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|e|store_err("inspection attempt",e))?;
                if state=="active" {
                    let note=match &result {Ok(note)=>note.clone(),Err(error)=>error.message_key.clone()};
                    store.conn.execute("UPDATE tasks SET progress_note=?1 WHERE id=?2",params![note,claim.task_id]).map_err(|e|store_err("inspection evidence",e))?;
                    store.worker_done(&WorkerDoneParams{
                        task_id:claim.task_id.clone(),dispatch_id:id.clone(),revision:revision.to_string(),
                        outcome:if result.is_ok(){WorkerOutcome::Succeeded}else{WorkerOutcome::Failed},
                        evidence_refs:vec![note],
                    },now_ms())?;
                }
                let (_,seq)=store.confirm_stop(id,now_ms())?;
                if let Some(end)=store.settle_terminal_run(run,now_ms())? {return Ok(end);}
                Ok(seq)
            })?;
            result?;
            last = Some(seq);
        }
        last.ok_or_else(|| fail("orch.error.noEligibleTask"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{
        AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    };
    use serde_json::json;

    #[test]
    fn inspect_three_independent_worktrees_preserves_source_and_other_runs() {
        let profile = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("/usr/bin/git")
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .current_dir(repo.path())
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "user.name=QA",
                        "-c",
                        "user.email=qa@example.invalid"
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "-q", "--template="]);
        std::fs::write(repo.path().join("file"), "original").unwrap();
        git(&["add", "file"]);
        git(&["commit", "-qm", "fixture"]);
        std::fs::write(repo.path().join("file"), "local draft").unwrap();
        let service = OrchestrationService::open_persistent(profile.path(), "g1").unwrap();
        let owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let plan = |id: &str, agent: &str| {
            let resp=service.execute(&owner,OrchestrationRequest{
                protocol:ORCHESTRATION_PROTOCOL_V1.into(),command:"run.plan".into(),request_id:id.into(),
                params:json!({"projectId":repo.path(),"baseRef":"HEAD","objective":"Inspect","leadAgent":agent})
            });
            resp.result.unwrap()["runId"].as_str().unwrap().to_owned()
        };
        let other = plan("other", "Codex");
        let run = plan("local", "Taomni Built-in");
        let before = service.subscribe("main").unwrap();
        let pinned = before
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["runId"] == run)
            .unwrap()["baseCommit"]
            .clone();
        assert_eq!(pinned.as_str().unwrap().len(), 40);
        git(&["commit", "--allow-empty", "-qm", "branch advanced"]);
        assert_eq!(
            service.inspect(&run).unwrap_err().message_key,
            "orch.error.commitChanged"
        );
        assert_eq!(plan("local", "Taomni Built-in"), run);
        let unchanged = service.subscribe("main").unwrap();
        assert!(
            unchanged
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["runId"] == run)
                .all(|t| t["attemptCount"] == 0 && t["baseCommit"] == pinned)
        );
        // Cancel from another thread after stage one, while stage two owns its slot.
        for command in ["run.approve", "worker.stop"] {
            let interrupted = plan(&format!("cancel via {command}"), "Taomni Built-in");
            let (claimed, waiting) = std::sync::mpsc::channel();
            let (resume, released) = std::sync::mpsc::channel();
            let timeout = std::time::Duration::from_secs(15);
            let stage = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|scope| {
                let run = &interrupted;
                let service = &service;
                let task = scope.spawn(move || {
                    service.inspect_with_claim(run, service.vault_epoch(), |claim| {
                        if stage.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
                            claimed.send(claim.task_id.clone()).unwrap();
                            released.recv_timeout(timeout).unwrap();
                        }
                    })
                });
                let current = waiting.recv_timeout(timeout).expect("stage two must claim");
                let cancel = service.execute(
                    &owner,
                    OrchestrationRequest {
                        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                        command: command.into(),
                        request_id: format!("cancel-inspection-{command}"),
                        params: if command == "worker.stop" {
                            json!({"taskId":current})
                        } else {
                            json!({"runId":interrupted,"decision":"cancel"})
                        },
                    },
                );
                resume.send(()).unwrap();
                assert!(cancel.ok, "{cancel:?}");
                let _ = task.join().unwrap();
            });
            service
                .with_store(|s| {
                    let states: String = s
                        .conn
                        .query_row(
                            "SELECT group_concat(state) FROM
                (SELECT state FROM tasks WHERE run_id=?1 ORDER BY rowid)",
                            [&interrupted],
                            |r| r.get(0),
                        )
                        .unwrap();
                    assert_eq!(states, "completed,cancelled,cancelled");
                    assert_eq!(
                        s.conn
                            .query_row("SELECT state FROM runs WHERE id=?1", [&interrupted], |r| {
                                r.get::<_, String>(0)
                            })
                            .unwrap(),
                        "settled"
                    );
                    assert_eq!(s.active_slot_count().unwrap(), 0);
                    Ok(())
                })
                .unwrap();
        }
        let run = plan("reviewed revision", "Taomni Built-in");
        service.inspect(&run).unwrap();
        let snap = service.subscribe("main").unwrap();
        assert_eq!(snap.settings["activeSlots"], 0);
        assert_eq!(
            snap.tasks
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["runId"] == run && t["state"] == "completed")
                .count(),
            3
        );
        assert!(
            snap.tasks
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["runId"] == other)
                .all(|t| t["attemptCount"] == 0)
        );
        assert_eq!(
            std::fs::read_to_string(repo.path().join("file")).unwrap(),
            "local draft"
        );
        let completed = snap
            .runs
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == run)
            .unwrap();
        assert_eq!(completed["state"], "settled");
        let mut pins = std::collections::BTreeSet::new();
        for task in snap
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["runId"] == run)
        {
            let oid = task["baseCommit"].as_str().unwrap();
            assert_eq!(oid.len(), 40);
            pins.insert(oid);
        }
        assert_eq!(pins.len(), 1);
        let paths = service
            .with_store(|s| {
                let mut stmt = s
                    .conn
                    .prepare("SELECT DISTINCT worktree_path FROM worktrees WHERE run_id=?1")
                    .unwrap();
                Ok(stmt
                    .query_map([&run], |r| r.get::<_, String>(0))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect::<Vec<_>>())
            })
            .unwrap();
        assert_eq!(paths.len(), 3);
        assert!(paths.iter().all(|p| !Path::new(p).exists()));
        assert!(!repo.path().join(".git/worktrees").exists());
        assert!(service.inspect(&run).is_err());
    }
}
