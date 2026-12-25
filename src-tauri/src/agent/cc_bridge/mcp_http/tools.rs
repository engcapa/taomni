use super::handler::CcHandler;
use super::parameters::DelegateTaskParams;
use super::parameters::ListSessionsParams;
use super::parameters::OpenSessionEditorParams;
use super::parameters::PermissionParams;
use super::parameters::ReadCaptureParams;
use super::parameters::ReadTerminalTailParams;
use super::parameters::RunCapturedParams;
use super::parameters::RunInTerminalParams;
use super::parameters::SaveAsRunbookParams;
use super::parameters::SearchHistoryParams;
use super::parameters::SftpDownloadParams;
use super::parameters::SftpUploadParams;
use super::parameters::SwitchTabParams;
use super::parameters::as_value;
use super::permissions::decide_permission;
use super::permissions::enforce_inline_permission;
use super::scope::enforce_session_scope;
use super::scope::fill_session_id;
use super::scope::normalize_tool_name;
use crate::agent::tools::ToolCall;
use rmcp::ErrorData;
use rmcp::ServerHandler;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::model::Content;
use rmcp::model::ServerCapabilities;
use rmcp::model::ServerInfo;
use rmcp::service::RequestContext;
use rmcp::service::RoleServer;
use rmcp::tool;
use rmcp::tool_handler;
use rmcp::tool_router;

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

#[tool_router(vis = "pub(super)")]
impl CcHandler {
    #[tool(
        name = "list_sessions",
        description = "列出所有已保存的 SSH/终端会话（可按名称/主机过滤）"
    )]
    pub(super) async fn list_sessions(
        &self,
        Parameters(p): Parameters<ListSessionsParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        self.scope(&ctx)?;
        let q = p.query.unwrap_or_default().to_lowercase();
        let state = self.app_state();
        let db = state
            .core
            .db
            .lock()
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let sessions = crate::session::db::list_sessions(&db, None)
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let lines: Vec<String> = sessions
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.name.to_lowercase().contains(&q)
                    || s.host.to_lowercase().contains(&q)
            })
            .map(|s| {
                format!(
                    "{}: {} ({}@{}:{})",
                    s.id,
                    s.name,
                    s.username.as_deref().unwrap_or(""),
                    s.host,
                    s.port
                )
            })
            .collect();
        Ok(CallToolResult::success(vec![Content::text(
            lines.join("\n"),
        )]))
    }

    #[tool(
        name = "search_history",
        description = "搜索命令历史记录并返回匹配的命令列表"
    )]
    pub(super) async fn search_history(
        &self,
        Parameters(p): Parameters<SearchHistoryParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        self.scope(&ctx)?;
        let state = self.app_state();
        let db = state
            .core
            .db
            .lock()
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let results = crate::history::db_search(&db, &p.query, 20)
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(CallToolResult::success(vec![Content::text(
            results.join("\n"),
        )]))
    }

    #[tool(
        name = "read_terminal_tail",
        description = "读取当前活跃终端最近 N 行输出（需 user_invoked=true）"
    )]
    pub(super) async fn read_terminal_tail(
        &self,
        Parameters(p): Parameters<ReadTerminalTailParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let mut args = as_value(&p);
        fill_session_id(&mut args, &scope);
        enforce_session_scope(&scope, &args).map_err(|e| ErrorData::invalid_params(e, None))?;
        self.dispatch_side_effect(&scope, "read_terminal_tail", args)
            .await
    }

    #[tool(
        name = "run_in_terminal",
        description = "在指定会话的终端中执行命令（危险动作，需用户确认）"
    )]
    pub(super) async fn run_in_terminal(
        &self,
        Parameters(p): Parameters<RunInTerminalParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let mut args = as_value(&p);
        fill_session_id(&mut args, &scope);
        enforce_session_scope(&scope, &args).map_err(|e| ErrorData::invalid_params(e, None))?;
        let is_readonly = !scope.confirm_readonly
            && crate::agent::cmd_classify::classify(&p.command)
                == crate::agent::cmd_classify::CommandClass::ReadOnly;
        enforce_inline_permission(&self.app, &scope, "run_in_terminal", &args, is_readonly).await?;
        // Defense in depth: re-run the blacklist even though permission_prompt
        // already did (CC may have an allowlist that skips the prompt).
        let call = ToolCall {
            tool: "run_in_terminal".into(),
            args: args.clone(),
        };
        crate::agent::safety::check_tool_call(&call)
            .map_err(|e| ErrorData::invalid_params(e, None))?;
        self.dispatch_side_effect(&scope, "run_in_terminal", args)
            .await
    }

    #[tool(
        name = "switch_tab",
        description = "旧版兼容工具；打开/切换 Taomni 会话请优先使用 taomni_control.session_open，切换已打开标签请用 taomni_control.tab_switch。"
    )]
    pub(super) async fn switch_tab(
        &self,
        Parameters(p): Parameters<SwitchTabParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        self.dispatch_side_effect(&scope, "switch_tab", as_value(&p))
            .await
    }

    #[tool(
        name = "open_session_editor",
        description = "旧版兼容工具；打开 Taomni 会话编辑器请优先使用 taomni_control.session_open_editor。"
    )]
    pub(super) async fn open_session_editor(
        &self,
        Parameters(p): Parameters<OpenSessionEditorParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        self.dispatch_side_effect(&scope, "open_session_editor", as_value(&p))
            .await
    }

    #[tool(
        name = "sftp_upload",
        description = "上传一个或多个本地文件/目录到绑定的 SFTP 会话；local_path 传单个，local_paths 传多个；remote_path 可为远端目录，单文件时也可为完整目标路径。超过 60 MiB 时界面会提示耗时和进度。危险动作需用户确认。"
    )]
    pub(super) async fn sftp_upload(
        &self,
        Parameters(p): Parameters<SftpUploadParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let mut args = as_value(&p);
        fill_session_id(&mut args, &scope);
        enforce_session_scope(&scope, &args).map_err(|e| ErrorData::invalid_params(e, None))?;
        enforce_inline_permission(&self.app, &scope, "sftp_upload", &args, false).await?;
        self.dispatch_side_effect(&scope, "sftp_upload", args).await
    }

    #[tool(
        name = "sftp_download",
        description = "从绑定的 SFTP 会话下载远程文件/目录到本地目录；若目标已存在，界面会自动加序号避免覆盖。"
    )]
    pub(super) async fn sftp_download(
        &self,
        Parameters(p): Parameters<SftpDownloadParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let mut args = as_value(&p);
        fill_session_id(&mut args, &scope);
        enforce_session_scope(&scope, &args).map_err(|e| ErrorData::invalid_params(e, None))?;
        self.dispatch_side_effect(&scope, "sftp_download", args)
            .await
    }

    #[tool(
        name = "save_as_runbook",
        description = "把一组命令打包成 Runbook（写动作，需用户确认）"
    )]
    pub(super) async fn save_as_runbook(
        &self,
        Parameters(p): Parameters<SaveAsRunbookParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let args = as_value(&p);
        enforce_inline_permission(&self.app, &scope, "save_as_runbook", &args, false).await?;
        self.dispatch_side_effect(&scope, "save_as_runbook", args)
            .await
    }

    #[tool(
        name = "run_captured",
        description = "在绑定会话主机上运行命令并完整捕获输出（stdout+stderr+退出码），只返回摘要；用于输出很大、需要后续 grep/分页分析的场景，避免把大量输出灌进上下文。之后用 read_capture 检索。reflect_session=false（默认）在独立通道运行（输出干净、与交互 shell 状态隔离）；true 在当前交互会话内运行并可见（保留 cwd/环境，仅支持 POSIX 远端 SSH）。危险动作需用户确认。"
    )]
    pub(super) async fn run_captured(
        &self,
        Parameters(p): Parameters<RunCapturedParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let mut args = as_value(&p);
        fill_session_id(&mut args, &scope);
        enforce_session_scope(&scope, &args).map_err(|e| ErrorData::invalid_params(e, None))?;
        let is_readonly = !scope.confirm_readonly
            && crate::agent::cmd_classify::classify(&p.command)
                == crate::agent::cmd_classify::CommandClass::ReadOnly;
        enforce_inline_permission(&self.app, &scope, "run_captured", &args, is_readonly).await?;
        // Defense in depth: re-run the blacklist (permission_prompt already did,
        // but CC may have an allowlist that skips the prompt).
        let call = ToolCall {
            tool: "run_captured".into(),
            args: args.clone(),
        };
        crate::agent::safety::check_tool_call(&call)
            .map_err(|e| ErrorData::invalid_params(e, None))?;
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        self.run_captured_impl(&scope, &p.command, p.reflect_session, session_id)
            .await
    }

    #[tool(
        name = "read_capture",
        description = "检索 run_captured 的完整输出：op=head|tail|range|grep|jq|stats（grep 用正则、jq 用 jq 表达式）。每次返回有界，必要时用 grep/range 收窄。只读、限本线程自己的捕获。"
    )]
    pub(super) async fn read_capture(
        &self,
        Parameters(p): Parameters<ReadCaptureParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        self.read_capture_impl(&scope, &p).await
    }

    #[tool(
        name = "permission_prompt",
        description = "Approve or deny a Claude Code tool call per Taomni's safety rules + human-in-the-loop confirmation."
    )]
    pub(super) async fn permission_prompt(
        &self,
        Parameters(p): Parameters<PermissionParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;

        // CC sends MCP tools as `mcp__taomni__<tool>`; grade the bare name.
        let tool_name = normalize_tool_name(&p.tool_name).to_string();

        // 3.6 — a confidently read-only shell command waives the *confirmation*
        // card (unless the user forced confirm-all via config). Anything not
        // provably read-only stays Mutating (the safe default) and still
        // confirms. The safety checks inside `decide_permission` always run, so
        // this only ever waives confirmation, never safety.
        let is_readonly = !scope.confirm_readonly
            && matches!(
                tool_name.as_str(),
                "Bash" | "run_in_terminal" | "run_captured"
            )
            && p.tool_input
                .get("command")
                .and_then(|v| v.as_str())
                .map(|cmd| {
                    crate::agent::cmd_classify::classify(cmd)
                        == crate::agent::cmd_classify::CommandClass::ReadOnly
                })
                .unwrap_or(false);

        Ok(decide_permission(&self.app, &scope, &p.tool_name, &p.tool_input, is_readonly).await)
    }

    #[tool(
        name = "delegate_task",
        description = "Internal-only sub-task delegation resolving coordinator identity, run, parent task, epoch, and effective grants strictly from Core SQLite state (R3-06 / CR-16 / TASK-21c)."
    )]
    pub(super) async fn delegate_task(
        &self,
        Parameters(p): Parameters<DelegateTaskParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = self.scope(&ctx)?;
        let now = crate::orchestration::store::now_ms();
        let state = self.app_state();
        let service = state.core.orchestration.service().clone();
        if service.is_vault_locked() {
            return Err(ErrorData::invalid_params("vault_locked", None));
        }
        let vault_epoch = service.vault_epoch();
        let est_nano = p
            .estimated_nano
            .as_deref()
            .and_then(|s| s.parse::<u128>().ok());

        // R3-06: Resolve active dispatch, run, parent task, coordinator role, epoch, and persisted
        // parent grant strictly from Core SQLite session binding (`sessions.native_session_ref == scope.thread_id`).
        // NEVER trust caller-supplied run_id, parent_task_id, role, or requested_scope as parent authority!
        let receipt = service
            .with_store(|store| {
                use rusqlite::OptionalExtension;
                let binding: Option<(String, String, String, i64, String, String, Option<String>)> = store
                    .conn
                    .query_row(
                        "SELECT d.id, t.id, t.run_id, d.epoch,
                                COALESCE(json_extract(t.spec_json, '$.role'), 'worker'),
                                t.requested_scope_json,
                                (SELECT w.worktree_path FROM worktrees w WHERE w.owner_dispatch_id = d.id LIMIT 1)
                         FROM sessions s
                         JOIN dispatches d ON d.id = s.dispatch_id
                         JOIN tasks t ON t.id = d.task_id AND t.active_dispatch_id = d.id
                         JOIN runs r ON r.id = t.run_id
                         WHERE s.native_session_ref = ?1
                           AND d.state = 'active' AND d.fenced_at IS NULL
                           AND r.state = 'active'
                         ORDER BY s.updated_at DESC LIMIT 1",
                        [&scope.thread_id],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                                r.get(6)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|e| format!("binding lookup failed: {e}"))?;
                let Some((
                    bound_dispatch_id,
                    bound_task_id,
                    bound_run_id,
                    bound_epoch,
                    bound_role,
                    task_scope_raw,
                    bound_wt_root,
                )) = binding
                else {
                    return Err("Unauthorized: bridge session is not bound to an active orchestration dispatch".into());
                };
                if bound_role != "coordinator" {
                    return Err("Unauthorized: only an active coordinator dispatch may invoke delegate_task".into());
                }
                if (!p.run_id.trim().is_empty() && p.run_id != bound_run_id)
                    || (!p.parent_task_id.trim().is_empty() && p.parent_task_id != bound_task_id)
                {
                    return Err("ScopeDenied: cross-run or cross-task delegation denied".into());
                }

                // Resolve effective parent grant from `grants` table if present, intersected with task approved scope.
                let mut parent_actions: std::collections::BTreeSet<String> =
                    serde_json::from_str::<Vec<String>>(&task_scope_raw)
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                let grant_row: Option<(String, i64, Option<i64>)> = store
                    .conn
                    .query_row(
                        "SELECT actions_json, expires_at, revoked_at FROM grants
                         WHERE dispatch_id = ?1 AND run_id = ?2
                         ORDER BY created_at DESC LIMIT 1",
                        rusqlite::params![bound_dispatch_id, bound_run_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| format!("grant lookup failed: {e}"))?;
                let mut grant_expires_at = now + 60_000;
                if let Some((g_actions_raw, g_exp, g_revoked)) = grant_row {
                    if g_revoked.is_some() || g_exp <= now {
                        return Err("Unauthorized: parent dispatch grant expired or revoked".into());
                    }
                    let g_actions: std::collections::BTreeSet<String> =
                        serde_json::from_str::<Vec<String>>(&g_actions_raw)
                            .unwrap_or_default()
                            .into_iter()
                            .collect();
                    parent_actions = parent_actions.intersection(&g_actions).cloned().collect();
                    grant_expires_at = g_exp;
                }

                let principal = crate::orchestration::contract::AuthenticatedPrincipal {
                    subject: format!("coordinator:{bound_task_id}"),
                    role: crate::orchestration::contract::PrincipalRole::Coordinator,
                    channel: "internal-mcp".into(),
                    device_id: None,
                    run_id: Some(bound_run_id.clone()),
                    dispatch_id: Some(bound_dispatch_id.clone()),
                    epoch: Some(bound_epoch as u64),
                    audience: "internal-mcp".into(),
                    authenticated_at_ms: now,
                };
                let parent_grant = crate::orchestration::policy::GrantScope {
                    actions: parent_actions,
                    permitted_labels: [crate::orchestration::policy::SensitivityLabel::Public]
                        .into_iter()
                        .collect(),
                    permitted_destinations: ["local".into()].into_iter().collect(),
                    worktree_root: bound_wt_root,
                    expires_at_ms: grant_expires_at,
                    vault_epoch,
                };
                let child_grant = crate::orchestration::policy::GrantScope {
                    actions: p.requested_scope.iter().cloned().collect(),
                    ..parent_grant.clone()
                };
                let input = crate::orchestration::delegate_mcp::DelegateTaskInput {
                    run_id: bound_run_id,
                    parent_task_id: bound_task_id,
                    title: p.title,
                    agent_id: p.agent_id,
                    requested_scope: p.requested_scope,
                    spec: p.spec,
                    budget_scope_key: p.budget_scope_key,
                    estimated_nano: est_nano,
                    strict_budget: p.strict_budget,
                };
                crate::orchestration::delegate_mcp::handle_internal_delegate_task(
                    store,
                    &principal,
                    &parent_grant,
                    &child_grant,
                    &input,
                    now,
                )
                .map_err(|e| format!("{:?}: {}", e.code, e.message_key))
            })
            .map_err(|e| ErrorData::invalid_params(e, None))?;
        let text = serde_json::to_string(&receipt).unwrap_or_else(|_| "{}".into());
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }
}

#[tool_handler]
impl ServerHandler for CcHandler {
    fn get_info(&self) -> ServerInfo {
        let mut info = ServerInfo::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.instructions =
            Some("Taomni in-app tools. Side-effect tools route through human confirmation.".into());
        info
    }
}
