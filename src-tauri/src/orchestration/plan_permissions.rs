//! Only the personally reviewed subset of the original plan can be granted.
use super::{ErrorCode, OrchestrationError, OrchestrationStore, Result, store_err};
use crate::orchestration::adapters::{AgentExecutionBoundary, agent_catalog};
use rusqlite::params;
use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
#[path = "plan_preset_tests.rs"]
mod preset_tests;

// Only compare entire catalog labels. Model namespaces, configured PTY
// selectors and separately pinned ACP peers have their own checks.
pub(super) fn check_plan_preset(raw: &str) -> Result<()> {
    let label: String = raw
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .nfkc()
        .collect();
    let blocked = agent_catalog().into_iter().any(|row| {
        (row.id.eq_ignore_ascii_case(&label) || row.name.eq_ignore_ascii_case(&label))
            && match row.execution_boundary {
                AgentExecutionBoundary::ManagedPrerequisites => false,
                AgentExecutionBoundary::NotDispatchable => true,
                AgentExecutionBoundary::LocalInspection => raw != row.name,
            }
    });
    if blocked {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.unsupportedAgent",
        ));
    }
    Ok(())
}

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
                    | "db.postgres.foreign_key"
                    | "db.postgres.relation_stats"
                    | "db.mysql.describe"
                    | "db.mariadb.describe"
                    | "db.panweidb.describe"
                    | "db.clickhouse.describe"
                    | "db.starrocks.describe"
                    | "db.trino.describe"
                    | "db.presto.describe"
                    | "db.sqlserver.describe"
                    | "db.oracle.describe"
                    | "hbase.get_flags"
                    | "db.mysql.indexes"
                    | "redis.get"
                    | "redis.get_counters"
                    | "redis.get_hash_flags"
                    | "redis.check_set_members"
                    | "redis.read_public_scores"
                    | "hbase.get"
                    | "redis.list_keys"
                    | "terminal.run"
                    | "ssh.verify_tree"
                    | "tunnel.read_health"
                    | "sftp.verify_file"
                    | "sftp.read_release"
                    | "sftp.read_public_text"
                    | "storage.object_size"
                    | "storage.verify_object"
                    | "storage.read_fields"
                    | "storage.read_paths"
                    | "storage.list_prefix"
                    | "llm.chat"
                    | "browser.snapshot"
                    | "browser.click"
                    | "viewer.read_public_xlsx"
                    | "viewer.compare_public_xlsx"
                    | "viewer.read_public_docx_table"
                    | "archive.list_public"
                    | "fs.list_selected"
                    | "workspace.include_graph"
                    | "session.read_public_profile"
                    | "session.read_public_profiles"
                    | "session.read_public_directory"
                    | "notes.read"
                    | "notes.search"
                    | "workspace.build"
                    | "workspace.test"
                    | "workspace.build_project"
                    | "workspace.test_project"
                    | "lsp.definition"
                    | "lsp.references"
                    | "lsp.rename"
                    | "dap.start"
            ))
}

impl OrchestrationStore {
    // Check the lead and every pending stage of older previews before
    // granting execution. Cancellation remains available on those previews.
    pub(super) fn check_stored_presets(&self, run: &str, lead: &str) -> Result<()> {
        check_plan_preset(lead)?;
        let read = |e| store_err("check planned agents", e);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT agent_id FROM tasks WHERE run_id=?1
               AND state IN ('pending','ready')
               AND json_extract(spec_json,'$.planOnly')=1",
            )
            .map_err(read)?;
        let agents = stmt
            .query_map([run], |row| row.get::<_, String>(0))
            .map_err(read)?;
        for agent in agents {
            let agent = agent.map_err(read)?;
            check_plan_preset(&agent)?;
            if agent == "Taomni Built-in" {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.builtInRequiresLocalInspect",
                ));
            }
        }
        Ok(())
    }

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
                     'fs.stat','fs.list','fs.list_selected','workspace.include_graph','git.list_branches','document.edit','model.request','pty.review','delegate.task','delegate.status','db.postgres.describe','db.postgres.indexes','db.postgres.foreign_key','db.postgres.relation_stats','db.mysql.describe','db.mariadb.describe','db.panweidb.describe','db.clickhouse.describe','db.starrocks.describe','db.trino.describe','db.presto.describe','db.sqlserver.describe','db.oracle.describe','hbase.get_flags','db.mysql.indexes','redis.get','redis.list_keys','redis.get_counters','redis.get_hash_flags','redis.check_set_members','redis.read_public_scores','hbase.get','terminal.run','ssh.verify_tree','tunnel.read_health','sftp.verify_file','sftp.read_release','sftp.read_public_text','storage.object_size','storage.verify_object','storage.read_fields','storage.read_paths','storage.list_prefix','llm.chat','browser.snapshot','browser.click','notes.search','notes.read','viewer.read_public_xlsx','viewer.compare_public_xlsx','viewer.read_public_docx_table','archive.list_public','session.read_public_profile','session.read_public_profiles','session.read_public_directory','workspace.build','workspace.test','workspace.build_project','workspace.test_project','lsp.definition','lsp.references','lsp.rename','dap.start'))",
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
                    | "db.postgres.foreign_key"
                    | "db.postgres.relation_stats"
                    | "db.mysql.describe"
                    | "db.mariadb.describe"
                    | "db.panweidb.describe"
                    | "db.clickhouse.describe"
                    | "db.starrocks.describe"
                    | "db.trino.describe"
                    | "db.presto.describe"
                    | "db.sqlserver.describe"
                    | "db.oracle.describe"
                    | "hbase.get_flags"
                    | "db.mysql.indexes"
                    | "redis.get"
                    | "redis.get_counters"
                    | "redis.get_hash_flags"
                    | "redis.check_set_members"
                    | "redis.read_public_scores"
                    | "hbase.get"
                    | "redis.list_keys"
                    | "terminal.run"
                    | "ssh.verify_tree"
                    | "tunnel.read_health"
                    | "sftp.verify_file"
                    | "sftp.read_release"
                    | "sftp.read_public_text"
                    | "storage.object_size"
                    | "storage.verify_object"
                    | "storage.read_fields"
                    | "storage.read_paths"
                    | "storage.list_prefix"
                    | "llm.chat"
                    | "browser.snapshot"
                    | "browser.click"
                    | "viewer.read_public_xlsx"
                    | "viewer.compare_public_xlsx"
                    | "viewer.read_public_docx_table"
                    | "archive.list_public"
                    | "fs.list_selected"
                    | "workspace.include_graph"
                    | "session.read_public_profile"
                    | "session.read_public_profiles"
                    | "session.read_public_directory"
                    | "notes.read"
                    | "notes.search"
                    | "workspace.build"
                    | "workspace.test"
                    | "workspace.build_project"
                    | "workspace.test_project"
                    | "lsp.definition"
                    | "lsp.references"
                    | "lsp.rename"
                    | "dap.start"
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
        if !scope.iter().any(|item| item == "model.request") && self.pending_owner_model(run)? {
            // Dropping the gateway would switch the executable to an
            // ordinary ACP worker, which needs a separate plan.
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
    pub(in crate::orchestration) fn pending_owner_model(&self, run: &str) -> Result<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks t JOIN json_each(t.requested_scope_json) a
             WHERE t.run_id=?1 AND t.agent_id IN ('ACP · Gemini','DeepSeek API') AND a.value='model.request'
               AND json_extract(t.spec_json,'$.planOnly')=1)",
                [run],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check original owner API plan", e))
    }

    pub(in crate::orchestration) fn reviewed_gemini(
        &self,
        run: Option<&str>,
        dispatch: Option<&str>,
    ) -> Result<bool> {
        self.reviewed_owner_model("google-gemini", run, dispatch)
    }

    pub(in crate::orchestration) fn reviewed_owner_model(
        &self,
        provider: &str,
        run: Option<&str>,
        dispatch: Option<&str>,
    ) -> Result<bool> {
        let Some(agent) = crate::orchestration::provider_label::owner_agent(provider) else {
            return Ok(false);
        };
        if run.is_none() && dispatch.is_none() {
            return Ok(false);
        }
        use rusqlite::OptionalExtension;
        let task:Option<String>=self.conn.query_row(
            "SELECT t.id FROM tasks t JOIN runs r ON r.id=t.run_id
                WHERE (?1 IS NULL OR r.id=?1) AND (?2 IS NULL OR EXISTS(
                    SELECT 1 FROM dispatches d WHERE d.id=?2 AND d.task_id=t.id AND d.agent_id=t.agent_id
                      AND d.epoch=1 AND d.attempt_seq=1 AND d.environment_id='local'))
                  AND r.lead_agent=?3 AND t.agent_id=r.lead_agent AND t.parent_task_id IS NULL
                  AND r.coordinator_principal='desktop-human' AND t.role='worker'
                  AND json_array_length(t.requested_scope_json)=2
                  AND EXISTS (SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='model.request')
                  AND EXISTS (SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  AND NOT EXISTS(SELECT 1 FROM tasks x WHERE x.run_id=r.id AND x.id!=t.id)",
            params![run,dispatch,agent],|r|r.get(0)
        ).optional().map_err(|e|store_err("verify personal model selection",e))?;
        match task {
            Some(task) => self.approved_model_plan(&task),
            None => Ok(false),
        }
    }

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
        #[cfg(target_os = "linux")]
        crate::orchestration::model_gateway::check_gemini_plan(self, task, true, now)?;
        let changed=self.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at)
             SELECT 'model.plan.v1.'||t.id,json_object('generation',?3,'run',?2,'agent',t.agent_id),?4
             FROM tasks t WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id IN ('Claude Code','Codex','ACP · Gemini','DeepSeek API') AND t.parent_task_id IS NULL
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
               WHERE t.id=?1 AND t.agent_id IN ('Claude Code','Codex','ACP · Gemini','DeepSeek API') AND t.parent_task_id IS NULL
                 AND (json_extract(s.value_json,'$.agent')=t.agent_id
                   OR (t.agent_id='Claude Code' AND json_type(s.value_json,'$.agent') IS NULL))
                 AND json_extract(t.spec_json,'$.planOnly')=0
                 AND json_extract(s.value_json,'$.generation')=?2 AND json_extract(s.value_json,'$.run')=t.run_id)",
            params![task,self.generation()],|r|r.get(0),
        ).map_err(|e|store_err("verify approved model plan",e))
    }
}

/// Every approved model has a read-only task and a distinct destination.
/// The Gemini CLI sees only the literal objective. A reviewed dialog
/// pair can be added by Core only after a separate personal decision.
pub(super) fn model_selection(
    input: &super::CreateRunParams,
    optional_scope: &[String],
) -> Result<bool> {
    let model_review = optional_scope.iter().any(|s| s == "model.request");
    if (input.lead_agent.trim().eq_ignore_ascii_case("DeepSeek API")
        && (!model_review || input.lead_agent != "DeepSeek API"))
        || model_review
            && (!cfg!(target_os = "linux")
                || (crate::orchestration::provider_label::owner_provider(&input.lead_agent)
                    .is_some()
                    && (input.objective != input.objective.trim() || input.objective.is_empty()))
                || optional_scope.len() != 1
                || !matches!(
                    input.lead_agent.as_str(),
                    "Claude Code" | "Codex" | "ACP · Gemini" | "DeepSeek API"
                ))
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidApprovedScope",
        ));
    }

    Ok(model_review)
}
