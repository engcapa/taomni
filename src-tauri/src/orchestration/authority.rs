//! Transactional Run, subtree, and principal binding verification (R4-03, R4-04).
//!
//! All checks run inside the SQLite write transaction against authoritative DB state so
//! Coordinators can never control tasks, dispatches, questions, gates, or mailboxes in
//! another Run or outside their own delegated subtree.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::{MAX_PARENT_DEPTH, store_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone)]
pub(crate) struct BoundCaller {
    pub task_id: String,
    pub run_id: String,
    pub dispatch_id: String,
    pub task_role: String,
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
}

fn cross_run_denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.crossRunDenied")
}

/// Resolve an active, unfenced Worker/Coordinator caller's authoritative DB identity.
pub(crate) fn resolve_bound_caller(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
) -> Result<BoundCaller, OrchestrationError> {
    if !matches!(
        actor.role,
        PrincipalRole::Worker | PrincipalRole::Coordinator
    ) {
        return Err(denied());
    }
    let dispatch_id = actor.dispatch_id.as_deref().ok_or_else(denied)?;
    let run_id = actor.run_id.as_deref().ok_or_else(denied)?;
    let epoch = i64::try_from(actor.epoch.ok_or_else(denied)?).map_err(|_| denied())?;
    let row: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT t.id, t.role
             FROM dispatches d
             JOIN tasks t ON d.id = t.active_dispatch_id AND d.task_id = t.id
             JOIN runs r ON t.run_id = r.id
             WHERE d.id = ?1 AND t.run_id = ?2 AND d.epoch = ?3
               AND d.state = 'active' AND d.fenced_at IS NULL AND r.state = 'active'
               AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id
                   AND s.context_generation=d.epoch AND s.foreground_state='reconnecting')
               AND (d.agent_id!='acp-v2' OR COALESCE((
                  SELECT e.event_type='dispatch.acp_reconnected' FROM events e
                  WHERE e.generation=?4 AND e.entity_id=d.id AND e.run_id=t.run_id AND e.revision=d.epoch
                    AND e.event_type IN ('dispatch.acp_reconnecting','dispatch.acp_reconnected','dispatch.acp_reconnect_failed')
                  ORDER BY e.seq DESC LIMIT 1),1))",
            params![dispatch_id, run_id, epoch,store.generation()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("resolve bound caller", e))?;
    let Some((task_id, task_role)) = row else {
        return Err(denied());
    };
    if actor.role == PrincipalRole::Coordinator && task_role != "coordinator" {
        return Err(denied());
    }
    Ok(BoundCaller {
        task_id,
        run_id: run_id.to_string(),
        dispatch_id: dispatch_id.to_string(),
        task_role,
    })
}

/// Return `true` iff `target_task_id` belongs to `run_id` AND equals `ancestor_task_id` or is
/// a descendant of `ancestor_task_id` along `parent_task_id` links.
pub(crate) fn is_task_in_subtree(
    store: &OrchestrationStore,
    run_id: &str,
    ancestor_task_id: &str,
    target_task_id: &str,
) -> Result<bool, OrchestrationError> {
    let mut current = Some(target_task_id.to_string());
    let max_hops = (MAX_PARENT_DEPTH as usize) + 8;
    for _ in 0..max_hops {
        let Some(tid) = current else {
            return Ok(false);
        };
        let row: Option<(String, Option<String>)> = store
            .conn
            .query_row(
                "SELECT run_id, parent_task_id FROM tasks WHERE id = ?1",
                [&tid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("walk task ancestry", e))?;
        let Some((t_run, parent)) = row else {
            return Ok(false);
        };
        if t_run != run_id {
            return Ok(false);
        }
        if tid == ancestor_task_id {
            return Ok(true);
        }
        current = parent;
    }
    Ok(false)
}

/// Verify inside the write transaction that `actor` is authorized to control `target_task_id`.
pub(crate) fn verify_actor_controls_task(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    target_task_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    if !is_task_in_subtree(store, &caller.run_id, &caller.task_id, target_task_id)? {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to control `target_dispatch_id`.
pub(crate) fn verify_actor_controls_dispatch(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    target_dispatch_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let target_task: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT t.id, t.run_id FROM dispatches d JOIN tasks t ON t.id = d.task_id WHERE d.id = ?1",
            [target_dispatch_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup dispatch target task", e))?;
    let Some((task_id, run_id)) = target_task else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.dispatchNotFound",
        ));
    };
    if run_id != caller.run_id
        || !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &task_id)?
    {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to answer `question_id` on `dispatch_id`.
pub(crate) fn verify_actor_controls_question(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    question_id: &str,
    dispatch_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let row: Option<(String, String, String)> = store
        .conn
        .query_row(
            "SELECT q.dispatch_id, t.id, t.run_id
             FROM questions q
             JOIN dispatches d ON d.id = q.dispatch_id
             JOIN tasks t ON t.id = d.task_id
             WHERE q.id = ?1",
            [question_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup question target", e))?;
    let Some((q_disp, task_id, run_id)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.questionNotFound",
        ));
    };
    if q_disp != dispatch_id || run_id != caller.run_id {
        return Err(cross_run_denied());
    }
    if task_id == caller.task_id
        || !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &task_id)?
    {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to resolve `gate_id`.
pub(crate) fn verify_actor_controls_gate(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    gate_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let row: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT run_id, target_id FROM gates WHERE id = ?1",
            [gate_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup gate target", e))?;
    let Some((run_id, target_id)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.gateNotFound",
        ));
    };
    if run_id != caller.run_id {
        return Err(cross_run_denied());
    }
    if !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &target_id)? {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Prevent sending mail into a mailbox owned by a different Run.
pub(crate) fn verify_mail_recipients_in_run(
    store: &OrchestrationStore,
    run_id: &str,
    mailbox_id: &str,
    recipients: &[String],
) -> Result<(), OrchestrationError> {
    let targets: Vec<&str> = if recipients.is_empty() {
        vec![mailbox_id]
    } else {
        recipients.iter().map(String::as_str).collect()
    };
    for mb in targets {
        let existing_run: Option<String> = store
            .conn
            .query_row("SELECT run_id FROM mailboxes WHERE id = ?1", [mb], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| store_err("verify mailbox run", e))?;
        if let Some(owner_run) = existing_run {
            if owner_run != run_id {
                return Err(cross_run_denied());
            }
        }
    }
    Ok(())
}

pub(super) fn delegation_grant(
    store: &OrchestrationStore,
    caller: &BoundCaller,
    scope: &[String],
    now: i64,
) -> Result<String, OrchestrationError> {
    let row: Option<(String, String, String, String)> = store
        .conn
        .query_row(
            "SELECT g.id,g.actions_json,g.labels_json,g.destinations_json FROM grants g
         JOIN dispatches d ON d.id=g.dispatch_id AND d.grant_set_id=g.id
         WHERE d.id=?1 AND g.run_id=?2 AND g.revoked_at IS NULL AND g.expires_at>?3",
            params![caller.dispatch_id, caller.run_id, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| store_err("check delegation grant", e))?;
    let Some((id, raw, labels, destinations)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.grantRequired",
        ));
    };
    super::grant_lineage::live_binding(store, &caller.run_id, &id, now)?;
    let parse = |s: &str| serde_json::from_str::<Vec<String>>(s).unwrap_or_default();
    let actions = parse(&raw);
    if !actions.iter().any(|a| a == "delegate.task")
        || scope.iter().any(|a| !actions.contains(a))
        || !parse(&labels).iter().any(|a| a == "internal")
        || !parse(&destinations).iter().any(|a| a == "local:workspace")
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.exceedsParentScope",
        ));
    }
    Ok(id)
}

/// Delegated attempts inherit the live parent ceiling at claim time, even after a retry.
pub(super) fn mint_dispatch_grant(
    store: &OrchestrationStore,
    task: &str,
    run: &str,
    dispatch: &str,
    id: &str,
    now: i64,
) -> Result<(), OrchestrationError> {
    let inserted=store.conn.execute(
        r#"INSERT INTO grants(id,run_id,dispatch_id,parent_grant_id,resource_version,actions_json,
              labels_json,destinations_json,epoch,revoked_at,expires_at,created_at)
          SELECT ?1,?2,?3,g.id,COALESCE(g.resource_version,'v1'),t.requested_scope_json,
              COALESCE(g.labels_json,'["public","internal"]'),
              COALESCE(g.destinations_json,CASE WHEN json_array_length(t.requested_scope_json)=2
                AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='model.request')
                AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                THEN CASE t.agent_id
                    WHEN 'Claude Code' THEN '["local:workspace","model:anthropic"]'
                    WHEN 'Codex' THEN '["local:workspace","model:openai"]'
                    WHEN 'DeepSeek API' THEN '["local:workspace","model:deepseek"]'
                    WHEN 'ACP · Gemini' THEN '["local:workspace","model:google-gemini"]'
                    ELSE '[]' END
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('db.postgres.describe','db.postgres.indexes','db.postgres.foreign_key','db.postgres.relation_stats'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:postgresql"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('db.mysql.describe','db.mysql.indexes'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:mysql"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.mariadb.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:mariadb"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.panweidb.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:panweidb"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.clickhouse.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:clickhouse"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.starrocks.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:starrocks"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.trino.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:trino"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.presto.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:presto"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.sqlserver.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:sqlserver"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='db.oracle.describe')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:oracle"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='hbase.get_flags')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:hbase-flags"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('redis.get','redis.list_keys','redis.get_counters','redis.get_hash_flags','redis.check_set_members','redis.read_public_scores'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:redis"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='hbase.get')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:hbase"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='terminal.run')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:ssh"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='ssh.verify_tree')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:ssh-tree"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='tunnel.read_health')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:ssh-ready"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='sftp.verify_file')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:sftp"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='sftp.read_release')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:sftp-release"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='sftp.read_public_text')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:sftp-public-text"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('storage.object_size','storage.verify_object','storage.read_fields','storage.list_prefix'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:object"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='storage.read_paths')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","session:object-paths"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('notes.search','notes.read'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:notes"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='session.read_public_profile')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-session-name"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='session.read_public_profiles')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-session-names"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='session.read_public_directory')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-session-directory"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='viewer.read_public_docx_table')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-word-table"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='fs.list_selected')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:selected-directory"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='workspace.include_graph')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:include-graph"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='archive.list_public')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-archive"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='viewer.compare_public_xlsx')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-workbook-differences"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='viewer.read_public_xlsx')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:public-workbook"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='llm.chat')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:model"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('browser.snapshot','browser.click'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","browser:sandbox","browser:host:doc.rust-lang.org"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='dap.start')
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:debug-step"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('lsp.definition','lsp.references','lsp.rename'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:language"]'
                WHEN json_array_length(t.requested_scope_json)=2
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('workspace.build','workspace.test','workspace.build_project','workspace.test_project'))
                  AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
                  THEN '["local:workspace","local:execution"]'
                WHEN EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value IN ('pty.review','delegate.status'))
                  THEN '["local:workspace"]'
                ELSE '["local","local:workspace","local:desktop","ssh:fixed-session"]' END),
              COALESCE(g.epoch,1),NULL,MIN(?4,COALESCE(g.expires_at,?4)),?5
          FROM tasks t LEFT JOIN delegated_tasks dt ON dt.task_id=t.id
          LEFT JOIN grants g ON g.id=dt.grant_id AND g.run_id=t.run_id
          WHERE t.id=?6 AND t.run_id=?2 AND (dt.task_id IS NULL OR
            EXISTS (SELECT 1 FROM delegation_ceiling c
                    WHERE c.task_id=t.id AND c.grant_id=g.id AND c.expires_at>?5))"#,
        params![id,run,dispatch,now+86_400_000,now,task])
        .map_err(|e|store_err("mint dispatch grant",e))?;
    if inserted != 1 {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.grantRevokedOrExpired",
        ));
    }
    super::grant_lineage::live_binding(store, run, id, now)?;
    Ok(())
}
