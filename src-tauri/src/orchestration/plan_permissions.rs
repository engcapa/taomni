//! Only the personally reviewed subset of the original plan can be granted.
use super::{ErrorCode, OrchestrationError, OrchestrationStore, Result, store_err};
use rusqlite::params;

pub(crate) fn is_optional_plan_scope(scope: &str) -> bool {
    matches!(
        scope,
        "redis.info_readonly" | "db.describe_table" | "viewer.read_docx" | "fs.stat"
    ) || (cfg!(unix) && matches!(scope, "document.edit" | "fs.list" | "git.list_branches"))
        || (cfg!(target_os = "linux")
            && matches!(
                scope,
                "model.request"
                    | "pty.review"
                    | "delegate.task"
                    | "delegate.status"
                    | "db.postgres.describe"
                    | "db.postgres.indexes"
                    | "db.mysql.describe"
                    | "db.mysql.indexes"
                    | "redis.get"
                    | "redis.get_counters"
                    | "hbase.get"
                    | "redis.list_keys"
                    | "terminal.run"
                    | "sftp.verify_file"
                    | "storage.object_size"
                    | "storage.verify_object"
                    | "storage.read_fields"
                    | "storage.list_prefix"
                    | "llm.chat"
                    | "browser.snapshot"
                    | "browser.click"
                    | "notes.read"
                    | "notes.search"
                    | "workspace.build"
                    | "workspace.test"
                    | "workspace.build_project"
                    | "workspace.test_project"
                    | "lsp.definition"
                    | "lsp.references"
                    | "lsp.rename"
            ))
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn approve_requested_scope(
        &mut self,
        run_id: &str,
        planned_ids: &[String],
        approved_scope: Option<&[String]>,
        now: i64,
    ) -> Result<()> {
        #[cfg(unix)]
        crate::orchestration::git_branch_read::listing::enforce_scope(
            self,
            run_id,
            approved_scope,
        )?;
        if let Some(scope) = approved_scope {
            self.narrow_plan_scope(run_id, scope)?;
            self.remember_model_plan(run_id, planned_ids, scope, now)?;
            #[cfg(unix)]
            if scope.iter().any(|action| action == "git.list_branches") {
                crate::orchestration::git_branch_read::listing::remember(
                    self,
                    run_id,
                    planned_ids,
                    now,
                )?;
            }
            #[cfg(unix)]
            if scope.iter().any(|action| action == "fs.list") {
                for task in planned_ids {
                    let inserted = self.conn.execute(
                        "INSERT INTO settings(key,value_json,updated_at)
                         SELECT 'directory.plan.v1.'||t.id,
                            json_object('generation',?3,'run',t.run_id,'agent',t.agent_id,
                                        'scope',t.requested_scope_json,'project',r.project_id,
                                        'base',r.base_ref,'repo',r.pinned_repo_root,'commit',r.pinned_base_commit),?4
                         FROM tasks t JOIN runs r ON r.id=t.run_id
                         WHERE t.id=?1 AND t.run_id=?2 AND t.parent_task_id IS NULL
                           AND t.active_dispatch_id IS NULL AND json_extract(t.spec_json,'$.planOnly')=1",
                        params![task,run_id,self.generation(),now],
                    ).map_err(|e|store_err("approve directory listing plan",e))?;
                    if inserted != 1 {
                        return Err(super::stale());
                    }
                }
            }
        } else {
            let explicit: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks t, json_each(t.requested_scope_json) a
                 WHERE t.run_id=?1 AND json_extract(t.spec_json,'$.planOnly')=1
                   AND a.value IN ('redis.info_readonly','db.describe_table','viewer.read_docx',
                     'fs.stat','fs.list','git.list_branches','document.edit','model.request','pty.review','delegate.task','delegate.status','db.postgres.describe','db.postgres.indexes','db.mysql.describe','db.mysql.indexes','redis.get','redis.list_keys','redis.get_counters','hbase.get','terminal.run','sftp.verify_file','storage.object_size','storage.verify_object','storage.read_fields','storage.list_prefix','llm.chat','browser.snapshot','browser.click','notes.search','notes.read','workspace.build','workspace.test','workspace.build_project','workspace.test_project','lsp.definition','lsp.references','lsp.rename'))",
                    [run_id],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("check explicit domain approval", e))?;
            if explicit {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.invalidApprovedScope",
                ));
            }
        }
        Ok(())
    }

    /// Every stage must already permit the entire selected subset.
    pub(in crate::orchestration) fn narrow_plan_scope(
        &mut self,
        run: &str,
        scope: &[String],
    ) -> Result<()> {
        let invalid = || {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.invalidApprovedScope",
            )
        };
        if (scope.iter().any(|s| {
            matches!(
                s.as_str(),
                "model.request"
                    | "git.list_branches"
                    | "pty.review"
                    | "delegate.task"
                    | "delegate.status"
                    | "db.postgres.describe"
                    | "db.postgres.indexes"
                    | "db.mysql.describe"
                    | "db.mysql.indexes"
                    | "redis.get"
                    | "redis.get_counters"
                    | "hbase.get"
                    | "redis.list_keys"
                    | "terminal.run"
                    | "sftp.verify_file"
                    | "storage.object_size"
                    | "storage.verify_object"
                    | "storage.read_fields"
                    | "storage.list_prefix"
                    | "llm.chat"
                    | "browser.snapshot"
                    | "browser.click"
                    | "notes.read"
                    | "notes.search"
                    | "workspace.build"
                    | "workspace.test"
                    | "workspace.build_project"
                    | "workspace.test_project"
                    | "lsp.definition"
                    | "lsp.references"
                    | "lsp.rename"
            )
        }) && scope.len() != 2
            && !crate::orchestration::delegate_plan::status_scope(scope))
            || (scope.iter().any(|s| s == "delegate.status")
                && !crate::orchestration::delegate_plan::status_scope(scope))
            || scope.len() > 8
            || scope.iter().collect::<std::collections::HashSet<_>>().len() != scope.len()
            || !scope.iter().any(|s| s == "worktree:read")
            || scope.iter().any(|s| {
                !matches!(s.as_str(), "worktree:read" | "worktree:write")
                    && !is_optional_plan_scope(s)
            })
        {
            return Err(invalid());
        }
        let raw = serde_json::to_string(scope).map_err(|_| invalid())?;
        let widened: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=?1 AND json_extract(spec_json,'$.planOnly')=1
             AND EXISTS(SELECT value FROM json_each(?2) EXCEPT SELECT value FROM json_each(t.requested_scope_json)))",
             params![run,raw], |r|r.get(0)).map_err(|e|store_err("verify scope ceiling",e))?;
        if widened {
            return Err(invalid());
        }
        self.conn.execute("UPDATE tasks SET requested_scope_json=?2 WHERE run_id=?1 AND json_extract(spec_json,'$.planOnly')=1",
            params![run,raw]).map_err(|e|store_err("apply scope ceiling",e))?;
        Ok(())
    }
}

impl OrchestrationStore {
    /// A caller-written task scope or spec cannot opt a worker into egress.
    /// Persist a receipt only at the personal plan decision in this writer.
    pub(in crate::orchestration) fn remember_model_plan(
        &self,
        run: &str,
        planned: &[String],
        scope: &[String],
        now: i64,
    ) -> Result<()> {
        if !scope.iter().any(|s| s == "model.request") {
            return Ok(());
        }
        let [task] = planned else {
            return Err(super::stale());
        };
        if scope.len() != 2 || !scope.iter().any(|s| s == "worktree:read") {
            return Err(super::stale());
        }
        let changed=self.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at)
             SELECT 'model.plan.v1.'||t.id,json_object('generation',?3,'run',?2,'agent',t.agent_id),?4
             FROM tasks t WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id IN ('Claude Code','Codex') AND t.parent_task_id IS NULL
                AND t.active_dispatch_id IS NULL AND json_extract(t.spec_json,'$.planOnly')=1",
             params![task,run,self.generation(),now]
        ).map_err(|e|store_err("approve personal model plan",e))?;
        if changed != 1 {
            return Err(super::stale());
        }
        Ok(())
    }
    pub(in crate::orchestration) fn approved_model_plan(&self, task: &str) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN settings s ON s.key='model.plan.v1.'||t.id
               WHERE t.id=?1 AND t.agent_id IN ('Claude Code','Codex') AND t.parent_task_id IS NULL
                 AND (json_extract(s.value_json,'$.agent')=t.agent_id
                   OR (t.agent_id='Claude Code' AND json_type(s.value_json,'$.agent') IS NULL))
                 AND json_extract(t.spec_json,'$.planOnly')=0
                 AND json_extract(s.value_json,'$.generation')=?2 AND json_extract(s.value_json,'$.run')=t.run_id)",
            params![task,self.generation()],|r|r.get(0),
        ).map_err(|e|store_err("verify approved model plan",e))
    }
}
