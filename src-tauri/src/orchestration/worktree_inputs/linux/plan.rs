//! Only the first analysis task in an ordinary desktop code plan can
//! receive the selected sample. No inherited, delegate or device scope.
use super::*;

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Plan {
    pub generation: String,
    pub run: String,
    pub task: String,
    pub revision: i64,
    pub root: PathBuf,
    pub base: String,
    pub commit: String,
    pub agent: String,
    witness: String,
}

impl Plan {
    pub fn pending(s: &OrchestrationStore, run: &str, task: &str) -> Result<Self> {
        let initial = Self::read(s, run, task, None)?;
        let valid:bool=s.conn.query_row(
            "SELECT (SELECT count(*) FROM tasks WHERE run_id=?1)=3
             AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.run_id=?1 AND (
                t.attempt_count<>0 OR t.active_dispatch_id IS NOT NULL OR t.parent_task_id IS NOT NULL
                OR t.role IS NOT 'worker' OR t.state NOT IN ('pending','ready')
                OR t.requested_scope_json IS NOT ?2
                OR json_extract(t.spec_json,'$.planOnly') IS NOT 1
                OR json_type(t.spec_json,'$.approvedAtMs') IS NOT NULL
                OR json_type(t.spec_json,'$.approvedBy') IS NOT NULL))
             AND NOT EXISTS (SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1)
             AND NOT EXISTS (SELECT 1 FROM worktrees WHERE run_id=?1)",
            params![run,json!(["worktree:read","worktree:write"]).to_string()],|r|r.get(0)
        ).map_err(|_|changed())?;
        if !valid {
            return Err(denied());
        }
        Ok(initial)
    }

    fn read(s: &OrchestrationStore, run: &str, task: &str, active: Option<&str>) -> Result<Self> {
        let (project,root,base,commit,agent,revision,body):(String,String,String,String,String,i64,String)=s.conn.query_row(
            "SELECT r.project_id,r.pinned_repo_root,r.base_ref,r.pinned_base_commit,t.agent_id,t.revision,
              json_array(t.id,t.branch,t.created_at,r.created_at,r.objective,
                  json_remove(t.spec_json,'$.planOnly','$.approvedBy','$.approvedAtMs'))
             FROM runs r JOIN tasks t ON t.run_id=r.id
             WHERE r.id=?1 AND t.id=?2 AND r.state='active' AND r.coordinator_principal='desktop-human'
               AND t.parent_task_id IS NULL AND t.role='worker' AND r.lead_agent=t.agent_id
               AND t.agent_id IN ('Claude Code','Codex') AND t.branch='task/'||r.id||'/analyze'
               AND t.active_dispatch_id IS ?3 AND t.state=CASE WHEN ?3 IS NULL THEN 'ready' ELSE 'running' END
               AND json_extract(t.spec_json,'$.phase')='analyze'
               AND json_extract(t.spec_json,'$.projectId')=r.project_id
               AND json_extract(t.spec_json,'$.objective')=r.objective
               AND json_extract(t.spec_json,'$.pinnedBaseCommit')=r.pinned_base_commit
               AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
               AND json_type(t.spec_json,'$.modelId') IS NULL
               AND json_type(t.spec_json,'$.acpPeerRef') IS NULL
               AND json_type(t.spec_json,'$.ptyPeerRef') IS NULL
               AND NOT EXISTS(SELECT 1 FROM task_deps WHERE task_id=t.id)
               AND NOT EXISTS(SELECT 1 FROM delegated_tasks WHERE task_id=t.id)
               AND NOT EXISTS(SELECT 1 FROM tasks x WHERE x.run_id=t.run_id AND x.id<>t.id
                   AND json_extract(x.spec_json,'$.phase')='analyze')",
            params![run,task,active],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
        ).map_err(|_|changed())?;
        if project!=root || !Path::new(&root).is_absolute() || !is_id(&commit,40)
            || root.len()>4096 || base.is_empty() || base.len()>256 || revision<0
            || [&root,&base].iter().any(|v|v.chars().any(|c|c.is_control()||matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))) {
            return Err(denied());
        }
        Ok(Self {
            generation: s.generation().into(),
            run: run.into(),
            task: task.into(),
            root: root.into(),
            revision,
            base,
            commit,
            agent,
            witness: hash(&body)?,
        })
    }

    pub fn active(
        &self,
        s: &OrchestrationStore,
        dispatch: &str,
        id: &str,
        at: i64,
        now: i64,
    ) -> Result<String> {
        let mut current = Self::read(s, &self.run, &self.task, Some(dispatch))?;
        if current.revision != self.revision.checked_add(2).ok_or_else(changed)? {
            return Err(changed());
        }
        current.revision = self.revision;
        if self != &current || at > now {
            return Err(changed());
        }
        let valid:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN dispatches d ON d.task_id=t.id
               JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
               JOIN worktrees w ON w.owner_dispatch_id=d.id AND w.task_id=t.id AND w.run_id=t.run_id
               WHERE t.id=?1 AND d.id=?2 AND t.attempt_count=1 AND d.attempt_seq=1
                AND t.active_dispatch_id=d.id AND t.requested_scope_json=?3 AND d.epoch=1
                AND d.agent_id=t.agent_id AND d.environment_id='local' AND d.slot_held=1
                AND g.parent_grant_id IS NULL AND g.actions_json=t.requested_scope_json AND g.epoch=d.epoch
                AND g.resource_version='v1' AND g.revoked_at IS NULL AND g.expires_at>?5
                AND json(g.labels_json)=json_array('public','internal')
                AND json(g.destinations_json)=json_array('local','local:workspace','local:desktop','ssh:fixed-session')
                AND d.fenced_at IS NULL AND d.state='starting' AND d.submission='prepared' AND d.settled_at IS NULL
                AND json_extract(t.spec_json,'$.planOnly')=0
                AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
                AND json_extract(t.spec_json,'$.approvedAtMs')=?4 AND d.created_at>=?4 AND d.created_at<=?5
                AND w.id=?6 AND w.id='wt-'||d.id AND w.quarantined=0 AND w.repo_root=?7 AND w.base_commit=?8
                AND (SELECT COUNT(*) FROM dispatches x WHERE x.task_id=t.id)=1
                AND (SELECT COUNT(*) FROM worktrees x WHERE x.task_id=t.id)=1
                AND NOT EXISTS(SELECT 1 FROM settings WHERE key='worktree.cleanup.v1.'||w.id))",
            params![self.task,dispatch,json!(["worktree:read"]).to_string(),at,now,id,self.root.to_str(),self.commit],
            |r|r.get(0)
        ).map_err(|_|changed())?;
        if !valid {
            return Err(denied());
        }
        crate::orchestration::grant_lineage::dispatch_binding(s, &self.run, dispatch, now)
    }
}
