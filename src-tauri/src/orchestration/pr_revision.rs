//! Consume change notifications only when the matching commit already exists locally.
//! Never fetch or interpolate remote comments into agent instructions.
use super::{
    contract::{CreateRunParams, ErrorCode, OrchestrationError},
    scheduler::store_err,
    service::OrchestrationService,
    store::OrchestrationStore,
    worktree_mgr::WorktreeManager as Git,
};
use rusqlite::{OptionalExtension, params};
use std::path::Path;

/// Match the approved repository identity and a locally available commit. No fetch or hook.
pub(super) fn verify_checkout(root: &Path, repo: &str, head: &str) -> bool {
    if !super::pr_poll::valid_repo(repo)
        || head.len() != 40
        || !head.bytes().all(|b| b.is_ascii_hexdigit())
        || root.canonicalize().ok().as_deref() != Some(root)
    {
        return false;
    }
    let git = |args: &[&str]| Git::run_safe_git(root, args).ok();
    git(&["rev-parse", "--show-toplevel"])
        .and_then(|path| Path::new(&path).canonicalize().ok())
        .as_deref()
        == Some(root)
        && git(&["remote", "get-url", "origin"]).as_deref()
            == Some(format!("https://github.com/{repo}.git").as_str())
        && git(&["rev-parse", "--verify", &format!("{head}^{{commit}}")])
            .is_some_and(|oid| oid.eq_ignore_ascii_case(head))
}

impl OrchestrationStore {
    pub(super) fn verify_watch_checkout(
        &self,
        run: &str,
        repo: &str,
        head: &str,
    ) -> Result<(), OrchestrationError> {
        let stale =
            || OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.invalidWatch");
        let root: String = self
            .conn
            .query_row(
                "SELECT pinned_repo_root FROM runs WHERE id=?1 AND state!='archived'",
                [run],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        if !verify_checkout(Path::new(&root), repo, head) {
            return Err(stale());
        }
        Ok(())
    }

    /// A later wake or paused/closed watch invalidates only its untouched plan.
    /// Never cancel or archive an already approved or dispatched run.
    pub(super) fn supersede_pr_revision(
        &mut self,
        key: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let plan:Option<String> = self.conn.query_row(
            "SELECT q.plan FROM pr_revision_queue q JOIN runs r ON r.id=q.plan
             WHERE q.pr_key=?1 AND r.state='active'
             AND EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=r.id)
             AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=r.id
                 AND (COALESCE(json_extract(t.spec_json,'$.planOnly'),0)!=1
                      OR t.state NOT IN ('pending','ready')))
             AND NOT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE t.run_id=r.id)",
            [key],|r|r.get(0)).optional().map_err(|e|store_err("resolve superseded PR revision",e))?;
        if let Some(plan) = plan {
            self.approve_or_cancel_plan(
                &plan,
                "pr-watch:superseded",
                "cancel",
                None,
                None,
                None,
                now,
            )?;
            self.conn
                .execute(
                    "UPDATE pr_revision_queue SET plan=NULL WHERE pr_key=?1 AND plan=?2",
                    params![key, plan],
                )
                .map_err(|e| store_err("clear superseded PR plan", e))?;
            self.append_event(
                Some(&plan),
                &plan,
                2,
                "pr.watch.plan_superseded",
                &serde_json::json!({"prKey":key,"planId":plan}),
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?;
        }
        Ok(())
    }
}

pub(super) fn consume(service: &OrchestrationService, now: i64) {
    if service.is_frozen() || service.is_vault_locked() {
        return;
    }
    let rows = service
        .with_store(|s| {
            // Rotate a bounded batch per sweep. Missing local objects stay eligible
            // on wraparound without starving later wakes or fetching anything.
            let mut cursor = service
                .pr_revision_cursor
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut stmt = s
                .conn
                .prepare(
                    "SELECT q.pr_key,q.head,q.wake_seq,r.coordinator_principal,
            r.pinned_repo_root,r.lead_agent,w.repo_id,w.run_id FROM pr_revision_queue q
            JOIN pr_watches w ON w.pr_key=q.pr_key JOIN runs r ON r.id=w.run_id
            WHERE q.plan IS NULL AND w.head_oid=q.head AND w.paused=0 AND w.terminated=0
            AND r.pinned_repo_root IS NOT NULL AND r.lead_agent!='Taomni Built-in'
            ORDER BY (q.wake_seq,q.pr_key) <= (?1,?2), q.wake_seq,q.pr_key LIMIT 32",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map(params![cursor.0, cursor.1], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let rows = mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            if let Some(last) = rows.last() {
                *cursor = (last.2, last.0.clone());
            }
            Ok(rows)
        })
        .unwrap_or_default();
    for (key, head, seq, owner, root, lead, repo, watched_run) in rows {
        if !verify_checkout(Path::new(&root), &repo, &head) {
            continue;
        }
        let result=service.commit(|s|{
            let inserted=s.conn.execute("UPDATE pr_revision_queue SET plan='preparing' WHERE pr_key=?1 AND wake_seq=?2 AND plan IS NULL
                AND EXISTS(SELECT 1 FROM pr_watches w WHERE w.pr_key=?1 AND w.head_oid=?3
                    AND w.repo_id=?4 AND w.run_id=?5 AND w.paused=0 AND w.terminated=0)",
                params![key,seq,head,repo,watched_run]).map_err(|e|store_err("claim PR wake",e))?;
            if inserted==0{return Ok(());}
            s.verify_watch_checkout(&watched_run,&repo,&head)?;
            let input=CreateRunParams{project_id:root,base_ref:head.clone(),lead_agent:lead,policy_ref:None,
                objective:format!("Review PR {key} at its pinned commit. Inspect the checkout and propose corrections for review.")};
            let (run,_,_)=s.create_plan(&owner,&input,now)?;
            s.narrow_plan_scope(&run,&["worktree:read".into()])?;
            s.conn.execute("UPDATE pr_revision_queue SET plan=?2 WHERE pr_key=?1 AND wake_seq=?3 AND plan='preparing'",params![key,run,seq])
                .map_err(|e|store_err("attach PR plan",e))?;
            s.append_event(Some(&run),&run,1,"pr.watch.plan_ready",
                &serde_json::json!({"prKey":key,"headOid":head,"wakeSeq":seq.to_string(),"planId":run}),now)
                .map_err(|e|super::scheduler::store_msg_err(&e))?;
            Ok(())
        });
        if result.is_err() {
            tracing::debug!("PR revision waiting for matching local checkout");
        }
    }
}
