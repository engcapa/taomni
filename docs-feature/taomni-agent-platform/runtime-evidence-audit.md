# Agent 平台逐项证据与开发差距复核

本表补充[架构设计](../taomni-agent-platform-design.md)、[详细设计](../taomni-agent-platform-detailed-design.md)、[交付计划](delivery.md) §2–3 和[原终审](final-p0-p2-audit.md) §1–5。2026-12-31 按 R1280 及之前的实现复核，R1300 更新 TASK-17c 及 D17，代表用例见各行。它是一份源码快照，未绑定发行 SHA。本文的路径、符号和用例均可在仓库复查。

**结论**　26 个主任务拆成 43 个可单独验收的任务项，19 项 AC 均应保留。原终审以 P0–P2 为界，故只列 40 个任务项和 18 个 AC。这里补回 P3 的 TASK-24a、24b、24c 与 AC-16。19 域中要分开核实独立 Worker、本人专用 IPC、普通桌面已连接会话及仅做策略检查的接口。42 个预设里只有 3 个声明支持受管外部协议，1 个提供本地检查。当前未据此关闭任何 AC。

## 1　优先核对的生产差距

1. **TASK-18、20c 与 AC-12 需要补生产诊断结果的逐项来源和独立后续执行。** R1176–R1180 的 `A/FleetHandoff.tsx#FleetHandoff` 和 `L/taskHandoff.ts#handoffSelection` 允许从空移交状态显式选择字段、收件任务和用途。`O/handoff_review.rs#prepare` 读取原任务，`O/handoff_review.rs#recheck` 在确认阶段核对两端修订、能力和信箱。U`O/handoff_review_tests.rs#r1176_changes_to_either_task_capability_or_mailbox_invalidate_delivery` 与 TC-AGENT-266(B) 覆盖这条链的不同部分。真实消费必须走 `O/mailbox.rs#complete_consumed_handoff`，本人不能代签。R1276–R1280 的 `W/diagnosis.rs#lookup` 和 `O/handoff_review.rs#recheck` 在 PostgreSQL 列检查失败后复核原权限或路由分类。U`W/diagnosis_tests.rs#r1276_diagnostic_issue_is_a_fixed_code_with_owner_only_provenance` 检查本机信箱，H`W/hosted.rs#orchestration_native_postgres_denies_additional_application_grants` 在托管临时库拒绝额外权限后继续核对独立收件任务。仍需证明其他生产字段出自哪次获准读取，撤权后不得交付，开发树测试和 PR 的接收与结果必须独立可查。
2. **TASK-23 与 AC-15 仅对固定的计算器命令形成了生产映射。** R1186–R1190 的 `O/plugin_bridge.rs#default_core_plugin_registry` 只登记 Calculator 0.1.1 的 `calculator/rates/read`，要求原生宿主与 fs.dataDir。`T/plugin/dispatch/agent_rates.rs#VERSION` 和 `O/plugin_rates/mod.rs#execute` 限定本人读取已签模块的本机汇率摘要。U`O/plugin_rates/tests.rs#r1186_rates_live_mapping_denies_disabled_ambiguous_or_newer_manifests`、TC-AGENT-268(B) 和 TC-AGENT-RATES-01(N) 分别提供拒绝向量、界面流程和待托管的真实缓存场景。原六条例子只保留在测试夹具。其他操作应逐项核对精确版本、operation_kind、实际声明权限与撤回，不得把签名模块的单一读取扩展为任意 invoke。
3. **TASK-20a 与 AC-18 的支持等级和实际可调度范围有差异。** 设计 §4.1 要求 8–10 个实测 Tier 1 并提及 Tier 2 候选。源码为 4 个 tier1、1 个 tier2、37 个 tier3。即使四个 tier1 全部取得同源证据，按最低目标仍有 4 个名额未补。若采用外部协议口径，需先明确本地检查是否计入。应先确定候选、固定厂商与程序版本、补实际适配和授权边界，再逐项验收。切换标签不能补足执行证据。ZCode、DeepSeek Harness 是设计候选，现有 deepseek-coder 或其他近名 ID 不能据名称推断等价。

**证据如何读**　D 代表尚需开发或修正映射。U、H 标在测试源码前，U 为本地单元或静态向量，H 为只能在受控环境运行的原生、联网、进程或仓库场景。B 和 N 是用例声明的 browser 和 native 模式。X 为需要外部权限、实例、设备、签名或特定运行时的条件。用例只作为相关证据入口，同一个用例可能只覆盖该行的某一个操作。这里没有执行测试，没有把源码、方案或历史通过记录计为本次通过。原始结果缺失时保留“待托管”或“待外部验收”，D 项需另外跟踪。

**路径缩写**　T = `src-tauri/src`，O = `src-tauri/src/orchestration`，W = `src-tauri/src/orchestration/worker_sessions`，C = `src-tauri/crates/taomni-cli/src`，S = `src`，A = `src/components/agents`，L = `src/lib/orchestration`，F = `src-tauri/tests/fixtures`，G = `.github`，R 为仓库根。井号后是函数、类型、命令、字段或稳定的文字定位符。原清单中的 TC-ORCH-001–018 是规划编号，取样时 cases 目录中无相应文件。本表按用途引用现有真实 ID，不假定一对一替代。

## 2　任务逐项核对

主项 TASK-07、TASK-09、TASK-14、TASK-17、TASK-19、TASK-20、TASK-21、TASK-22、TASK-24 均继续按交付计划中的字母拆分验收。其他主项独立列示。首次实验保留为历史证据，不将 spike 当作生产运行时。

| 任务 | 现有链路与边界 | 单元或托管入口及代表用例 | 仍需开发或验收 |
|---|---|---|---|
| TASK-01 | `T/runtime/bootstrap.rs#bootstrap` → `T/runtime/mod.rs#try_start`，启动时区分主写者与观察者 | U`O/spike.rs#spike_invariants_mailbox_generation_fence_and_writer_lease` TC-MOBILE-003(N) | H 核对同一配置的第二写者及退出后的重新获得，补三端进程证据 |
| TASK-02 | `O/supervisor_actors.rs#spawn_and_submit_actor` 与 CC、Codex 受管通道 | H`O/cc_actor_tests.rs#d3_two_turn_resident_permissions_resume_and_eof_disconnect` TC-AGENT-141(B)、TC-AGENT-143(B) | X 两个真实已授权账号与固定 CLI 的原始双回合、权限、失败及费用证据。夹具进程只能证明协议 |
| TASK-03 | `O/effects.rs#settle_effect` 与 `O/ipc.rs#DiscoveryRecord` 处理效果回执及发现记录 | U`O/effects.rs#crash_recovery_voids_prepared_and_marks_dispatched_unknown_without_replay` TC-AGENT-011(B)、TC-AGENT-014(B) | H 按平台中断发送、写入和恢复，交叉核实原操作与目标计数 |
| TASK-04 | `O/service.rs#open_persistent`、`O/writer_lease.rs#try_acquire`、`O/gates.rs#events_since` | U`O/p0a_tests.rs#task04_read_only_observer_and_events_resync_and_vault_lock_revocation` TC-AGENT-001(BN)、TC-AGENT-013(N) | H 恢复后旧窗口代次、快照晚到、备份中暂停及退出清理 |
| TASK-05 | `O/scheduler.rs#add_dependency`、`O/mailbox.rs#answer_question`、`O/gates.rs#resolve_gate` | U`O/p0a_tests.rs#task05_cross_run_round_robin_fairness_survives_restart` TC-AGENT-006(B)、TC-AGENT-015(B) | H 交错运行单槽、父子、多次失败与闸门冲突，留同任务时间线 |
| TASK-06 | `O/admission.rs#authorize`、`O/authority.rs#resolve_bound_caller` 及 `C/main.rs#main` | H`O/cli_test.rs#d6_cli_negative_matrix_rejects_wrong_profile_generation_epoch_audience_and_argv_token` TC-AGENT-013(N)、TC-AGENT-039(B) | X 不同 OS 主体、发现文件替换、配对错误及旧租约重试 |
| TASK-07a | `O/grant_lineage.rs#dispatch_binding`、`O/policy.rs#intersect` 及 `O/domain_auth.rs#authorize_domain_action` | U`O/grant_lineage.rs#grant_lineage_denies_revoked_ancestor_and_scope_expansion` TC-AGENT-147(B)、TC-AGENT-158(B) | H 按真实祖先、嵌套授权及敏感出口跨进程复验 |
| TASK-07b | `O/approval.rs#decide_approval` → `O/approval.rs#consume_approval_bound`，权限决定和效果分离 | U`O/approval.rs#approval_enforces_owner_preview_expiry_person_only_and_single_consume` TC-AGENT-004(B)、TC-AGENT-005(B)、TC-AGENT-033(N) | H 并发决定、主窗口转移、过期、锁定时的实际效果计数 |
| TASK-07c | `O/provider_guard.rs#sandbox`、`O/host_probe.rs#execute`，Windows 与 macOS 另有受信离线文本路径 | U`O/acp_document/mac_workspace_tests.rs#r431_macos_workspace_requires_the_primary_window_original_pin_and_all_reviews` TC-AGENT-065(B)、TC-AGENT-066(B)、TC-AGENT-115(B)、TC-AGENT-117(B)、TC-AGENT-219(B)、TC-AGENT-277(B)、TC-AGENT-281(B) | D 通用受管 Provider 的非 Linux 隔离未由有限离线路径代替。X 三端真实隔离和宿主不可达性 |
| TASK-08 | `O/worktree_mgr.rs#provision_attempt`、`O/checkpoints.rs#record_checkpoint`、`O/effects.rs#prepare_effect` | U`O/checkpoint_publication/artifacts/cleanup/conflict_copy_tests.rs#r906_absent_base_or_deleted_side_can_never_be_reconstructed_from_its_peers` TC-AGENT-179(B)、TC-AGENT-192(B)、TC-AGENT-196(B)、TC-AGENT-204(B)、TC-AGENT-212(B)、TC-AGENT-216(B) | D 无原始见证的异常留存继续隔离。H 真实冲突、索引、未确认副本与重启后原件一致 |
| TASK-09a | `O/cc_actor.rs#submit_prompt` → `O/cc_actor.rs#answer_permission`，单 writer、受限恢复 | H`O/resident_permission_hosted.rs#orchestration_native_claude_recovers_the_original_request_and_honors_cancellation` TC-AGENT-143(B) | X 厂商原始权限协议、真实失败和已登录续接，不能用受控替身充当现场 |
| TASK-09b | `O/codex_actor.rs#start_turn`、`O/codex_actor.rs#answer_permission`，请求 ID 与线程独立约束 | H`O/codex_actor_tests.rs#codex_actor_two_turns_string_and_numeric_ids_deny_write_and_resume_failure` TC-AGENT-141(B)、TC-AGENT-227(B)、TC-AGENT-229(B) | X 原线程复用、服务端先决议、用量修订与重连 |
| TASK-10 | `O/acp_actor.rs#submit_supervised_prompt`、`O/acp_peer.rs#check_claim`，v1 驻留与 v2 另行绑定 | H`O/acp_actor_tests.rs#acp_v1_two_turns_resident_only_permission_guard_and_v2_mismatch_rejection` TC-AGENT-047(B)、TC-AGENT-111(B)、TC-AGENT-121(B)、TC-AGENT-125(B)、TC-AGENT-131(B) | X 真实 v1 对端与 v2 声明逐项验收，v1 EOF 不能直接继承 v2 重开语义 |
| TASK-11 | `O/store/schema.rs#initialize_connection`、`O/store/backup.rs#backup_to_path_with_digest`、`O/retention.rs#retention_manifest` | U`O/store/restore_tests.rs#generation_change_freezes_queued_work_and_revokes_automation_not_history` TC-AGENT-036(B)、TC-AGENT-109(B)、TC-AGENT-150(B)、TC-AGENT-213(B)、TC-AGENT-259(B) | H 老数据连续升级两次、日志中断与权限保全，X Windows 原生文件身份和真实备份样本 |
| TASK-12 | `A/AgentsPlatformView.tsx#AgentsPlatformView`、`A/FleetTaskDetail.tsx#FleetTaskDetail` 与 `O/gates.rs#build_snapshot_for_window` | U`O/spike.rs#review_read_only_window_cannot_decide_from_shared_snapshot` TC-AGENT-001(BN)、TC-AGENT-018(B)、TC-AGENT-024(B)、TC-AGENT-025(B)、TC-AGENT-028(B)、TC-AGENT-029(B) | H 五入口同 Run、断线、焦点与双语布局、分离窗口原生键盘 |
| TASK-13 | `O/diff_review.rs#capture_git_diff_snapshot`、`O/reviews.rs#remap_review_anchor`、`A/FleetDiffReview.tsx#FleetDiffReview` | H`O/diff_review.rs#real_git_diff_two_revisions_rename_duplicates_viewed_and_followup_task` TC-AGENT-007(B)、TC-AGENT-026(N)、TC-AGENT-031(B) | H 双侧多行、重命名、重复上下文、批注遇版本变化与重开 |
| TASK-14a | `O/usage_reconcile.rs#find_cross_source_usage_match`、`O/usage_reconcile.rs#backfill_usage_dispatch_attribution`，账单与估算来源独立 | U`O/r4_p1_usage_race_tests.rs#r4_09_bidirectional_actor_and_scanner_reconcile_multiturn_late_correction_and_unknown` TC-AGENT-057(B)、TC-AGENT-103(B)、TC-AGENT-107(B)、TC-AGENT-112(B)、TC-AGENT-274(B)、TC-AGENT-275(B) | X 真实原生会话、fork、签发人、迟到更正与多代登录。无计量不得估成零 |
| TASK-14b | `A/FleetUsageView.tsx#FleetUsageView`、`A/FleetBillingHistory.tsx#FleetBillingHistory` | U`O/billing_tests.rs#r55_unattested_labels_and_wrong_account_or_turn_never_settle` TC-AGENT-009(B)、TC-AGENT-030(B)、TC-AGENT-058(B)、TC-AGENT-067(B)、TC-AGENT-073(N)、TC-AGENT-076(N) | H 对真实导入、续读、时区边界与多币种逐项读回，费用口径区分 |
| TASK-15 | `O/cli_install.rs#resolve_managed_cli_binary`、`O/cli_install.rs#install_user_shim`、`O/cli_install.rs#uninstall_user_shim` | H`O/cli_install.rs#hosted_cli_release_line_matches_core_without_a_profile_or_stdin` TC-AGENT-008(B)、TC-AGENT-013(N) | X Windows 安装器、两个 macOS 目标与 Linux 发行包的版本配对、替换、卸载和退场 |
| TASK-16 | `O/db_qualification.rs#engine_ro_policies` 与 `W/engine.rs#read`，见 §5 每引擎范围 | U`W/relation_stats_flows.rs#r1056_pg_stats_requires_a_dedicated_catalog_principal_and_an_isolated_worker_plan` TC-AGENT-051(B)、TC-AGENT-052(B)、TC-AGENT-242(B)、TC-AGENT-256(B)、TC-AGENT-258(B)、TC-AGENT-286(B) | D 元数据和公开开关不能替代一般只读 SQL、业务行或全部方言。X 一次性目标、服务端权限和取消证明 |
| TASK-17a | `W/mod.rs#single_plan`、`W/worker.rs#worker_session_read`，公共名称、固定命令和文件独立审批 | U`W/ssh_text_flows.rs#r731_original_lease_collects_once_after_a_fresh_view_decision_and_independent_second_read` TC-AGENT-063(B)、TC-AGENT-159(B)、TC-AGENT-177(B)、TC-AGENT-240(B) | D 通用会话管理、远端 PTY 和传输未覆盖。X 来源变化和真实取消 |
| TASK-17b | `O/domain_dispatch.rs#execute_domain_command`、`W/workspace/mod.rs#recipes`，普通 Git 读与独立工作区任务分开 | U`W/workspace/header_discovery_flows.rs#r1016_one_to_eight_discovered_inputs_still_need_the_original_exact_header_approval` TC-AGENT-105(B)、TC-AGENT-114(B)、TC-AGENT-202(B)、TC-AGENT-234(B)、TC-AGENT-236(B)、TC-AGENT-278(B)、TC-AGENT-DIRECTORY-02(B)、TC-AGENT-284(B)、TC-AGENT-GRAPH-01(B) | D 多语言工程、语义改名写入与一般索引。H 管理工具链和真实工作树前后身份 |
| TASK-17c | `O/fleet_search.rs#search_authorized`、`O/domain_dispatch.rs#notification.send`、`O/local_notice/mod.rs#execute`、`O/domain_dispatch.rs#clipboard.write_text` | U`O/history_index/group_lifecycle.rs#r956_cancel_subscription_ownership_vault_and_replacement_are_checked_before_release` TC-AGENT-070(B)、TC-AGENT-222(B)。U`O/local_notice/linux/ledger_tests.rs#r1296_attempt_and_completion_are_one_way_and_never_prove_screen_delivery` TC-AGENT-290(B)、TC-AGENT-NOTICE-01(B) | D 非 Linux 通知和剪贴板本人入口。X OS 剪贴板写与实际通知 |
| TASK-18 | `O/handoff_rt.rs#prepare_stored_handoff` → `O/handoff_rt.rs#confirm_and_deliver_handoff`，可形成有界信箱回执 | U`O/handoff_rt_tests.rs#handoff_rt_blocks_injection_and_secrets_enforces_human_confirm_target_lock_and_pending_guard` TC-AGENT-010(B)、TC-AGENT-031(B)、TC-AGENT-266(B)、TC-AGENT-286(B) | D 逐项来源证明及独立后续执行，见 §1。X 真实生产与开发主体分离 |
| TASK-19a | `T/mobile/orchestration_routes.rs#require_trusted_transport`、`T/mobile/orchestration_routes.rs#approve` | H`T/mobile/orchestration_routes_tests.rs#mobile_orchestration_enforces_r3_04_isolated_commit_host_clone_proxy_and_r3_05_transport_and_challenge` TC-AGENT-032(BN)、TC-MOBILE-003(N) | X 受信设备撤权、断线收件和本人限定操作，设备与桌面分别取证 |
| TASK-19b | `T/mobile/orchestration_clone.rs#start`、`T/mobile/orchestration_commit.rs#reconcile`、`O/mobile_handover.rs#decide_mobile_handover`、`O/mobile_handover.rs#withdraw_phone_offer` | H`T/mobile/orchestration_clone_tests.rs#mobile_clone_managed_process_cancel_revoke_and_reconcile` TC-MOBILE-022(B)、TC-AGENT-272(B) | X 一次性仓库和真机，核对原提交、授权撤回与重连。离线草稿无批准效力 |
| TASK-20a | `O/adapters.rs#agent_catalog`、`O/pty_catalog.rs#target`、`O/acp_peer.rs#background_tree_resume`，见 §6 | U`O/adapters.rs#acp_v1_v2_split_and_osc_incremental_parser_and_catalog_42` TC-AGENT-048(B)、TC-AGENT-084(B)、TC-AGENT-121(B)、TC-AGENT-197(B)、TC-AGENT-255(B)、TC-AGENT-270(B)、TC-AGENT-CLINE-01(N)、TC-AGENT-281(B) | D 预设分级、各提供方原生子任务投影。X 逐个固定版本、帧与退出证明 |
| TASK-20b | `O/races.rs#create_multi_model_race`、`O/races.rs#select_race_winner`、`O/checkpoints.rs#restore_git_checkpoint_verified` | H`O/r4_p1_usage_race_tests.rs#r4_10_race_explicit_models_three_models_and_midway_git_rollback` TC-AGENT-035(B)、TC-AGENT-056(B) | H 同 SHA 三个模型真实分支、失败保全、超限与独立索引恢复 |
| TASK-20c | `O/handoff.rs#prepare_handoff`、`O/mailbox.rs#complete_consumed_handoff` | U`O/r4_p0_auth_handoff_tests.rs#r4_04_handoff_ack_requires_real_recipient_consumption_delivery_id_and_generation` TC-AGENT-010(B)、TC-AGENT-031(B)、TC-AGENT-266(B)、TC-AGENT-286(B) | D 生产来源与消费结果的独立追溯。H 中断后只查原收件 ID，不能重投 |
| TASK-20d | `O/pr_poll.rs#poll_github_pr_snapshot`、`O/pr_delivery.rs#delivery`，读取与批准分开 | H`O/github_pr.rs#pr_preview_separates_approvals_invalidates_on_head_drift_blocks_automerge_and_reconciles` TC-AGENT-116(B)、TC-AGENT-118(B)、TC-AGENT-120(B)、TC-AGENT-122(B) | X 明确授权的测试仓、真实 checks、评论分页、头提交漂移及未知效果核对 |
| TASK-21a | `O/budget_store.rs#reserve_dispatch_budget_if_configured`、`O/budget_turn.rs#settle_budget_turn` | U`O/budget_store_tests.rs#persistent_budget_enforces_80_once_strict_unbounded_unknown_retention_and_reopen_idempotency` TC-AGENT-038(B)、TC-AGENT-081(B)、TC-AGENT-123(B)、TC-AGENT-142(B)、TC-AGENT-148(B)、TC-AGENT-247(B)、TC-AGENT-249(B)、TC-AGENT-273(B)、TC-AGENT-275(B)、TC-AGENT-276(B)、TC-AGENT-279(B)、TC-AGENT-280(B)、TC-AGENT-282(B)、TC-AGENT-283(B) | X 同账户多实例、不同账期、签发修订、并发与保留金额，未知费用继续冻结 |
| TASK-21b | `O/automation_loop.rs#run_automation_sweep_once`、`O/automation_rt.rs#verify_webhook_hmac_sha256`、`O/automation_rt.rs#reduce_pr_watch_tick` | U`O/automation_rt_tests.rs#cron_dst_dedupe_webhook_raw_hmac_persistence_and_blocked_reasons` TC-AGENT-035(B)、TC-AGENT-093(B)、TC-AGENT-118(B) | H 重复通知、失败退避和熔断，X 真实 PR 服务端序列与 webhook 重送 |
| TASK-21c | `O/delegate_server.rs#for_launch` → `O/delegate_mcp.rs#handle_internal_delegate_task`，仅限原内部主体 | U`O/delegate_plan_tests.rs#r127_invalid_mixed_or_unfunded_delegation_is_not_scheduled` TC-AGENT-050(B)、TC-AGENT-147(B)、TC-AGENT-158(B)、TC-AGENT-235(B) | H 真实 stdio、并发撤销、额度与祖先回收，外部 MCP 无此权限 |
| TASK-22a | `W/engine.rs#read`、`O/domain_download.rs#publish_verified`、`O/preview_server.rs#start`，见 D04–05、10–11、15、17 | U`O/domain_download_tests.rs#completed_partial_is_recovered_without_network` TC-AGENT-102(B)、TC-AGENT-172(B)、TC-AGENT-214(B)、TC-AGENT-230(B)、TC-AGENT-238(B)、TC-AGENT-262(B) | D 更广文件格式、调试控制、对象修改。X 模型原件、真实代理与下载恢复 |
| TASK-22b | `O/personal_mail/mod.rs#execute`、`A/FleetDeviceCalendar.tsx#FleetDeviceCalendar`，本机本人专用 | U`O/personal_mail/attachment_tests.rs#r966_strict_projection_excludes_all_untrusted_attachment_strings_and_header_fields` TC-AGENT-087(B)、TC-AGENT-089(B)、TC-AGENT-092(B)、TC-AGENT-146(B)、TC-AGENT-224(B) | D 邮件实际发送、远程日历同步、附件内容访问未开放。X 真正隔离的个人模块环境 |
| TASK-22c | `W/engine.rs#Web`、`W/engine.rs#Link` 与独立开发会话目录 | U`W/web_flows.rs#r376_public_document_review_rejects_another_actor_route_missing_consent_and_replay` TC-AGENT-106(B)、TC-AGENT-108(B)、TC-AGENT-155(B)、TC-AGENT-210(B)、TC-AGENT-240(B) | D 通用动态浏览、任意输入或截图。X 受信 HTTPS、网络取消及重定向 |
| TASK-22d | `O/local_ocr/mod.rs#execute`、`O/local_voice/mod.rs#execute`、`W/ssh/challenge.rs#complete` | U`O/local_voice/input_tests.rs#r671_exact_pcm16_size_range_and_signed_samples_leave_no_header_or_metadata` TC-AGENT-096(B)、TC-AGENT-165(B)、TC-AGENT-180(B)、TC-AGENT-261(B) | D 通用 MFA 与窗口选择，X 原生选择器、录屏权限、离线模型和真实密钥代理撤权 |
| TASK-23 | `O/plugin_bridge.rs#authorize_from_live_registry`、`T/commands/plugin.rs#on_plugin_disable_or_upgrade` | U`O/plugin_bridge.rs#inventory_projection_never_exposes_host_paths_or_claims_rpc` TC-AGENT-087(B)、TC-AGENT-096(B)、TC-AGENT-165(B)、TC-AGENT-268(B)、TC-AGENT-RATES-01(N) | D 见 §1，固定的汇率摘要不授予通用命令。X 新旧 Core × 签名清单与升级、禁用 |
| TASK-24a | `O/p3_dispatch.rs#execute_ssh_verified_service` → `O/p3_ssh_transport.rs#russh_exec_async` | U`O/p3_tests.rs#task24a_ssh_remote_env_fingerprint_freeze_disconnect_unverifiable_reconcile_and_vault_lock` TC-AGENT-032(BN) | X 原始指纹、固定执行器、网络断开与未知状态核实，面板开关不执行远程命令 |
| TASK-24b | `O/p3_im_bridge.rs#authorize_im_ingest`、`O/p3_im_bridge.rs#ingest_im_message` | U`O/p3_tests.rs#task24b_im_bot_whitelists_separate_ask_approve_person_only_denied_dedupe_and_revoke` TC-AGENT-032(BN) | X 真实测试租户、未列来源、重复事件与本人专用操作拒绝 |
| TASK-24c | `O/p3_external_mcp_rpc.rs#build_external_mcp_router`、`O/p3_external_mcp.rs#verify_external_mcp_token` | H`O/p3_mcp_tests.rs#task24c_external_mcp_loopback_server_ttl_cap_scope_supervised_human_only_and_revoke` TC-AGENT-032(BN) | X 第三方客户端、TTL 过期、撤权与内部身份越权拒绝 |
| TASK-25 | `F/orchestration_receipts.py#verify`、`G/workflows/qa-orchestration.yml#orchestration_receipts.py`，按过滤器选择和核对结果 | TC-AGENT-001(BN)、TC-AGENT-013(N)、TC-AGENT-024(B)、TC-AGENT-032(BN)、TC-AGENT-169(BN)、TC-AGENT-218(BN) | D 原 TC-ORCH 编号与实际案例缺逐项等价说明，性能预算要按设计逐项登记。H 原生、UI 契约与崩溃回归 |
| TASK-26 | `O/cli_install.rs#review`、`O/store/schema.rs#verify_read_only_schema` 与 `G/workflows/release.yml#workflow_dispatch` | H`O/cli_install.rs#hosted_cli_release_line_matches_core_without_a_profile_or_stdin` TC-AGENT-008(B)、TC-AGENT-013(N)、TC-AGENT-036(B)、TC-AGENT-263(B)、TC-AGENT-265(B)、TC-AGENT-267(B)、TC-AGENT-269(B)、TC-AGENT-271(B) | D 旧入口和兼容期退场以实际使用者为准。X 同一 SHA 升级、降版、签名、卸载、回滚及 G1–G11 |

## 3　AC 所需的独立结果

任务列为 §2 的叶子编号，关联源与测试均应合并查看。交付计划要求 TASK-25 随各期覆盖全部 AC，故每行均列入测试与性能核对。实际模式来自 YAML。H 与 X 只列需要留存的证据，不表示已执行。

| 验收 | 任务 | 对应入口或样例 | 尚欠的判定证据 |
|---|---|---|---|
| AC-01 | 01 04 11 25 | TC-MOBILE-003(N)、TC-AGENT-013(N) | H 无显示、双写者竞争、关窗继续运行、退出静止、还原后旧代次失效，分别保留租约、进程和水位 |
| AC-02 | 01 02 05 09a 21c 25 | U`O/spike.rs#spike_invariants_single_slot_early_answer_rotation_and_cancel` TC-AGENT-006(B)、TC-AGENT-015(B) | H 原时钟记录一槽三任务、早答不插队、Gate 冲突、三次失败及取消后只解锁一次 |
| AC-03 | 02 09a 09b 10 20a 25 | H`O/resident_permission_hosted.rs#orchestration_native_acp_resident_recovers_missed_decisions_on_the_original_pipe` TC-AGENT-131(B)、TC-AGENT-141(B)、TC-AGENT-143(B) | X 同版本 CC、Codex、ACP v1 各双回合，逐次权限、拒写、恢复失败和退出证据，托管夹具不替代厂商 |
| AC-04 | 03 04 06 15 24a 25 | TC-AGENT-013(N)、TC-AGENT-039(B)、TC-MOBILE-003(N) | X 两配置与两 OS 身份的管道或 UDS、私有文件、错误 audience、旧租约和输出污染反例 |
| AC-05 | 03 05 08 25 | U`O/spike.rs#spike_invariants_duplicate_done_param_mismatch_and_dag_promotion` TC-AGENT-011(B)、TC-AGENT-012(B)、TC-AGENT-014(B)、TC-AGENT-216(B) | H 重复 done、丢回执、断流后补齐事件、保全原对象。原目标计数不能增加 |
| AC-06 | 07a 07b 07c 17a 17b 17c 18 22a 22b 22c 22d 25 | U`O/executor.rs#secret_filter_catches_cross_chunk_token_and_ignores_short_words` TC-AGENT-159(B)、TC-AGENT-180(B)、TC-AGENT-224(B)、TC-AGENT-286(B) | D 独立信息流投影仍有限。H 父授权撤销、游标跨主体、错误标签和锁定时逐出口检查 |
| AC-07 | 02 07b 09a 09b 12 19a 25 | U`O/spike.rs#approval_cannot_cross_a_resume_epoch_and_late_answers_do_not_queue` TC-AGENT-004(B)、TC-AGENT-005(B)、TC-AGENT-033(N)、TC-AGENT-143(B)、TC-AGENT-229(B) | H 桌面、分离窗口、移动端争用、Claude 和 Codex 原请求决议、超时、并回和目标变更，只承认唯一原始决定 |
| AC-08 | 12 25 | TC-AGENT-018(B)、TC-AGENT-024(B)、TC-AGENT-025(B)、TC-AGENT-027(B)、TC-AGENT-028(B)、TC-AGENT-029(B) | H 五入口、1280×800、1150、800、明暗与字号端点、键盘、IME、焦点及同任务恢复 |
| AC-09 | 08 13 25 | U`O/reviews.rs#duplicate_identical_blocks_require_manual_confirmation` TC-AGENT-007(B)、TC-AGENT-026(N)、TC-AGENT-170(B)、TC-AGENT-204(B) | H 并发双目录、setup 变更、双侧多行批注、原索引和工作树均保全 |
| AC-10 | 14a 14b 25 | U`O/usage_reconcile.rs#two_candidate_observations_are_not_arbitrarily_merged` TC-AGENT-030(B)、TC-AGENT-058(B)、TC-AGENT-103(B)、TC-AGENT-227(B) | X 同一原生会话跨来源、半行轮转、fork、DST、价格过期和真实账单差异，按 T6–T8 逐值验证 |
| AC-11 | 16 17a 25 | TC-AGENT-051(B)、TC-AGENT-052(B)、TC-AGENT-053(B)、TC-AGENT-139(B)、TC-AGENT-242(B)、TC-AGENT-258(B)、TC-AGENT-286(B) | D SQL 开放范围见 §5。X 引擎和连接器逐项提供服务端实际身份、权限、断开取消、禁止写与前后校验和 |
| AC-12 | 18 20c 20d 22a 22b 22c 25 | TC-AGENT-010(B)、TC-AGENT-031(B)、TC-AGENT-116(B)、TC-AGENT-120(B)、TC-AGENT-266(B)、TC-AGENT-286(B) | D 核对字段的独立来源与后续执行回执。X 生产受限读取 → 本人核对字段 → 独立开发树 → 测试 → PR 预览完整证据链 |
| AC-13 | 19a 19b 25 | TC-AGENT-032(BN)、TC-MOBILE-003(N)、TC-MOBILE-022(B) | X 真实配对、创建、clone、commit 与接班，撤销后原设备不能继续，无离线批准 |
| AC-14 | 21a 21b 25 | TC-AGENT-035(B)、TC-AGENT-038(B)、TC-AGENT-093(B)、TC-AGENT-193(B)、TC-AGENT-249(B) | H 并发预留、重复 webhook、DST、80% 提示与读取失败。X 服务端 PR 事件、阈值和持久去重 |
| AC-15 | 23 25 26 | U`O/plugin_bridge.rs#stable_permission_floor_rejects_prerelease_and_malformed_versions` TC-AGENT-087(B)、TC-AGENT-165(B)、TC-AGENT-268(B)、TC-AGENT-RATES-01(N) | D 补其他模块的精确版本、命令及操作映射。X 已签名新旧目录、离线包、主机停用及升级权限失效 |
| AC-16 | 24a 24b 24c 25 | TC-AGENT-032(BN) | X 三套独立环境，SSH 断线不确定、IM 来源拒绝与外部 MCP 到期，不可接管内部权限 |
| AC-17 | 11 15 23 25 26 | TC-AGENT-013(N)、TC-AGENT-036(B)、TC-AGENT-109(B)、TC-AGENT-259(B) | H 连续升级两次、旧代次与授权不恢复。X 安装、还原、降版、卸载和 CLI 配对原件 |
| AC-18 | 20a 20b 20c 20d 25 | TC-AGENT-035(B)、TC-AGENT-048(B)、TC-AGENT-056(B)、TC-AGENT-121(B)、TC-AGENT-197(B)、TC-AGENT-255(B)、TC-AGENT-270(B)、TC-AGENT-CLINE-01(N)、TC-AGENT-281(B) | D 逐项等级、可移交历史和子任务投影。X 42 项证据、PTY 断帧、三模型、checkpoint、部分 checks 与难分类日志 |
| AC-19 | 17a 17b 17c 22a 22b 22c 22d 25 | TC-AGENT-060(B)、TC-AGENT-102(B)、TC-AGENT-172(B)、TC-AGENT-177(B)、TC-AGENT-203(B)、TC-AGENT-262(B)、TC-AGENT-278(B)、TC-AGENT-DIRECTORY-02(B)、TC-AGENT-284(B)、TC-AGENT-GRAPH-01(B) | H 逐域切页、重启续传、撤销与网络停止，代理错误不回退。X 真实下载、服务端取消及模块停用结果 |

## 4　按生产链区分 19 个业务域

- **W** 为 Linux 独立 Worker 的 Scope 路径。流程为 `O/plans.rs#create_scoped_plan` → `W/mod.rs#single_plan` → `O/plan_permissions.rs#approve_requested_scope` → `W/access.rs#remember`，再由 `W/mod.rs#Operation` 执行受限资源，`W/worker.rs#worker_session_read` 核验有效租约与原派发，`C/worker_session.rs#valid` 校验结果。`O/delegate_authority.rs#supports_agent` 对该路径允许的原始主控名为 Claude Code、Codex、ACP · Gemini、acp-v2。还需分别通过配置、实例、一次性批准、可用运行时、协议和启动条件。`O/gates.rs#project_worker_availability` 只表示配置可提供，不能证明工作完成。
- **G** 为 `O/domain_dispatch.rs#execute_domain_command`、`O/domain_dispatch_p2.rs#execute_p2_domain_command` 的通用入口。存在匹配分支并不说明普通 Fleet 计划能申请该权限。**M** 为本人专属流程。**L** 为 `O/live_reads.rs#read_live_session` 等已连接会话或当前桌面服务。不同路径的授权和证据不得互借。
- 本表 w 后的动作名精确对应 `W/engine.rs#from_action` 及 `W/engine.rs#action`。R1266–R1270 新增多个源文件的包含关系核对后共 53 个独立动作。该计数不包含其他独立能力，例如 Unix 指定 SQLite、具体文档、Git 分支，也不代表这些运行时已获验收。为避免域间重复，开发会话名称列在 D01，实际浏览列在 D13。

| 域 | 设计名 | 现有生产子集与证据 | 开发和外部证据 |
|---|---|---|---|
| D01 | 会话管理 | W w`session.read_public_profile`、w`session.read_public_profiles`、w`session.read_public_directory`，`W/dev_profiles/disclosure/directory.rs#deliver_directory` 绑定多页选择与单次交付。U`W/public_directory_flows.rs#r1046_directory_owner_list_pages_keep_exact_ordinals_and_hide_ineligible_profiles` TC-AGENT-184(B)、TC-AGENT-210(B)、TC-AGENT-240(B)、TC-AGENT-SESSIONS-01(B) | D 只提供开发会话的公开名称及授权用途。操作 session.list/get 也不能充当通用连接管理，创建与复制未覆盖。X 真目录撤权、锁定和替换 |
| D02 | 终端/SSH | W w`terminal.run` 为固定 Git HEAD 核对，`W/ssh/mod.rs#read`。U`W/ssh_flows.rs#r178_ssh_and_sftp_require_their_own_endpoint_current_lease_and_opaque_receipt` TC-AGENT-063(B)、TC-AGENT-180(B) | D 远端可交互 PTY、范围受控的其他命令。G ssh.exec 未接，受管 Agent PTY 不能替代。X 真实主机键、断开与只读账号 |
| D03 | 文件/SFTP/FTP | W w`fs.list_selected` 通过 `W/selected_list/delivery.rs#release_selected` 释放本人审核的一层公开名称。W w`sftp.verify_file`、w`sftp.read_release`、w`sftp.read_public_text`。G `O/domain_dispatch.rs#fs.list`、工作树写入另受约束。U`W/ssh_release_flows.rs#r641_release_is_separate_from_verification_and_only_the_original_worker_can_collect` TC-AGENT-064(B)、TC-AGENT-085(B)、TC-AGENT-159(B)、TC-AGENT-177(B)、TC-AGENT-228(B)、TC-AGENT-278(B)、TC-AGENT-DIRECTORY-02(B) | D 通用上传、下载、FTP、移动与删除均不能由三种读取推出。X 文件替换、目录越界、双重授权和撤回 |
| D04 | 代码工作区 | W w`workspace.build`、w`workspace.test`、w`workspace.build_project`、w`workspace.test_project`、w`workspace.include_graph`。多入口核对见 `W/selected_list/graph_owner.rs#graph_review` 和 U`W/workspace/include_graph_lifecycle.rs#r1266_include_graph_ready_worker_gets_topology_and_exact_impact_only_once`，`W/workspace/mod.rs#recipes`。G workspace.read 与 worktree.write 分开。 TC-AGENT-054(B)、TC-AGENT-114(B)、TC-AGENT-170(B)、TC-AGENT-234(B)、TC-AGENT-284(B)、TC-AGENT-GRAPH-01(B) | D 固定配方及有界多入口头文件关系已接，通用 SDK 与完整项目索引待补。H 真实编译器、只读源、产物和资源限制 |
| D05 | LSP / DAP | W w`lsp.definition`、w`lsp.references`、w`lsp.rename`、w`dap.start`，`W/workspace/language_rename.rs#confirm_rename` 和 `W/workspace/debug/mod.rs#live_debug`。U`W/workspace/header_rename_flows.rs#r1026_rename_preview_requires_the_explicit_read_only_command_and_never_a_write_or_path_list` TC-AGENT-086(B)、TC-AGENT-186(B)、TC-AGENT-202(B)、TC-AGENT-215(B)、TC-AGENT-230(B)、TC-AGENT-232(B)、TC-AGENT-234(B)、TC-AGENT-236(B) | D rename 仅预览，DAP 支持受限停点与整数返回，任意求值、改写、一般重构未接。H 真实 clangd 与 GDB 版本、原文件和坐标 |
| D06 | Git / PR / CI | G `O/git_branch_read.rs#read_branch`，M `O/github_pr.rs#preview_manual_pr_plan`、`O/pr_poll.rs#poll_github_pr_snapshot`。H`O/diff_review.rs#real_git_diff_two_revisions_rename_duplicates_viewed_and_followup_task` TC-AGENT-007(B)、TC-AGENT-105(B)、TC-AGENT-116(B)、TC-AGENT-118(B)、TC-AGENT-120(B)、TC-AGENT-122(B) | D 通用 blame、分支写、stash、rebase 等未由限定读、checkpoint 和单独 PR 入口覆盖。X 授权仓库与 GitHub 回执 |
| D07 | 数据库 | W w`db.postgres.describe`、w`db.postgres.indexes`、w`db.postgres.foreign_key`、w`db.postgres.relation_stats`、w`db.mysql.describe`、w`db.mysql.indexes`、w`db.mariadb.describe`、w`db.panweidb.describe`、w`db.clickhouse.describe`、w`db.starrocks.describe`、w`db.trino.describe`、w`db.presto.describe`、w`db.sqlserver.describe`、w`db.oracle.describe`。`O/sqlite_readonly.rs#open` 与 L 另列。 TC-AGENT-051(B)、TC-AGENT-052(B)、TC-AGENT-220(B)、TC-AGENT-226(B)、TC-AGENT-242(B)、TC-AGENT-244(B)、TC-AGENT-246(B)、TC-AGENT-248(B)、TC-AGENT-250(B)、TC-AGENT-252(B)、TC-AGENT-254(B)、TC-AGENT-256(B)、TC-AGENT-258(B) | D 多种目标仅有指定对象列目录，见 §5。X 验证连接器、实际服务端权限和取消，不将固定元数据视为自由查询资格 |
| D08 | Redis / HBase | W w`redis.list_keys`、w`redis.get`、w`redis.get_counters`、w`redis.get_hash_flags`、w`redis.check_set_members`、w`hbase.get`、w`hbase.get_flags`。U`W/redis_set_flows.rs#r886_set_catalog_requires_dedicated_private_credentials_public_enum_and_distinct_instance` TC-AGENT-053(B)、TC-AGENT-132(B)、TC-AGENT-139(B)、TC-AGENT-190(B)、TC-AGENT-208(B)、TC-AGENT-260(B) | D Redis 通用分页与修改、HBase 一般扫描未开。X 真实 ACL、逐项 Get 与取消 |
| D09 | 搜索/本地数据 | G `O/fleet_search.rs#search_authorized` 及 `O/domain_dispatch.rs#search.history`。M `O/history_index/cross/mod.rs#execute`，每个原运行独立授权。 TC-AGENT-003(B)、TC-AGENT-070(B)、TC-AGENT-222(B) | D 多源 FTS 和独立 Worker 跨运行授权不足。H 原授权集合缩窄、顺序与撤回，不得暴露正文片段 |
| D10 | 对象存储 | W w`storage.object_size`、w`storage.verify_object`、w`storage.read_fields`、w`storage.list_prefix`、w`storage.read_paths`，`W/objects/mod.rs#session`。U`W/object_paths_flows.rs#r1156_object_paths_reject_mixed_owner_revision_and_partial_leaf_consent` TC-AGENT-068(B)、TC-AGENT-069(B)、TC-AGENT-078(B)、TC-AGENT-149(B)、TC-AGENT-262(B) | D 固定版本、明确路径和小对象限制继续生效，写入、删除和一般预签未接。X 真实版本变更、代理、取消与重复键 |
| D11 | 笔记/文档 | W w`archive.list_public`、w`notes.read`、w`notes.search`、w`viewer.read_public_xlsx`、w`viewer.compare_public_xlsx`、w`viewer.read_public_docx_table`。M `W/notes/write/mod.rs#sole_editor` 及 `W/workbook/mod.rs#execute`。G archive.list/extract 和工作树编辑另审。U`W/word_table_flows.rs#r1036_docx_public_scope_never_inherits_owner_private_or_workbook_access` TC-AGENT-082(B)、TC-AGENT-154(B)、TC-AGENT-163(B)、TC-AGENT-169(BN)、TC-AGENT-171(B)、TC-AGENT-198(B)、TC-AGENT-206(B)、TC-AGENT-214(B)、TC-AGENT-218(BN)、TC-AGENT-238(B) | D 普通笔记原件改写、大文件及未选区域未开放。H 编辑器草稿、关系变化、文件身份和备份撤权。ZIP 在冻结时已有独立 Core 路径和 U`W/archive_member_flows.rs#r1166_archive_original_worker_receives_only_selected_logical_names_and_sizes_once`，仅选定逻辑名称与大小，配套界面和托管证据另计 |
| D12 | 邮件/日历/联系人 | M `O/personal_mail/mod.rs#run`、`O/personal_mail/attachment_review.rs#prepare`，缓存、本机日历和个人草稿隔离。G `O/domain_p2.rs#execute_personal_comms_action` 保持拒绝。 TC-AGENT-087(B)、TC-AGENT-088(B)、TC-AGENT-089(B)、TC-AGENT-092(B)、TC-AGENT-146(B)、TC-AGENT-199(B)、TC-AGENT-224(B) | D 通用 Worker、真实外发送信和同步日历未接。附件只向界面返回受限元数据，宿主内部可能读取更多缓存。X 签名 Mail、用户锁和撤权 |
| D13 | 浏览器 | W w`browser.snapshot`、w`browser.click` 通过 `W/companion.rs#exchange` 获取受信静态章节和显式链接。U`W/web_flows.rs#r376_report_is_bound_to_its_token_and_worker_and_does_not_replay_or_copy_html` TC-AGENT-106(B)、TC-AGENT-108(B) | D 不能从 click 名称推断动态浏览器输入、截图或任意登录。X HTTPS 代理、重定向、原主机与超时 |
| D14 | 截图/OCR/语音 | M `O/local_ocr/mod.rs#choose`、`O/local_voice/mod.rs#choose`。U`O/local_ocr/region/tests.rs#r1151_physical_pixels_only_map_to_exact_points_and_scale_changes_cancel_selection` TC-AGENT-096(B)、TC-AGENT-165(B)、TC-AGENT-261(B) | D 通用 Worker、任意窗口、其他录音及复杂显示布局未开放。X OS 选择器、截图权限、本地语音模型与取消 |
| D15 | 隧道/代理/本地服务 | W w`tunnel.read_health` 限定单个回环健康服务。G `O/preview_server.rs#serve` 仅固定纯文本，`W/route.rs#resolve` 处理出口。U`W/tunnel_flows.rs#r861_accepts_only_the_public_pinned_account_and_fixed_loopback_http_service` TC-AGENT-203(B) | D 无通用隧道管理和任意端口。X 原生 TTL、锁定、代理错误与停止后端口释放。公开绑定、高危服务保持禁止 |
| D16 | Vault / MFA | `W/ssh/challenge.rs#complete` 为固定 SSH 身份验证，M 与专用代理分开。U`W/ssh/challenge.rs#r746_only_one_fixed_non_echo_challenge_reaches_the_credential_broker` TC-AGENT-180(B) | D 其他认证及 HOTP 未覆盖。X 原模块、一次认证、撤权及 Vault 锁定。明文 OTP 和可回显代填不在授权范围 |
| D17 | 通知/剪贴板写/备份/本地 LLM | W w`llm.chat`。G `O/backup_domain.rs#execute_backup_action`、`O/domain_dispatch.rs#clipboard.write_text`、`O/domain_dispatch.rs#notification.send` 仅记本机事件。M `O/model_artifacts/mod.rs#execute` 管理模型。M `O/local_notice/mod.rs#execute` 仅 Linux 本人核对固定任务状态后提交，服务受理不证明送达。U`O/backup_domain.rs#backup_inventory_distinguishes_missing_from_unsafe_storage` TC-AGENT-060(B)、TC-AGENT-102(B)、TC-AGENT-104(B)、TC-AGENT-172(B) | H`O/local_notice/linux/hosted.rs#orchestration_native_owner_task_notice_confirms_only_daemon_acceptance` 须另行授权，TC-AGENT-290(B)、TC-AGENT-NOTICE-01(B) 使用合成记录。D 更多任务来源与系统服务。X 真实隔离模型、原生系统写及备份目标。剪贴板读、Agent 还原和删除备份永久禁止 |
| D18 | 插件系统 | M `O/plugin_rates/mod.rs#execute` 读取受限的汇率缓存。G `O/plugin_bridge.rs#project_plugin_inventory` 与 `O/plugin_bridge.rs#authorize_from_live_registry`。U`O/domain_gates.rs#plugin_mapping_blocks_disabled_frontend_only_and_missing_permission` TC-AGENT-087(B)、TC-AGENT-096(B)、TC-AGENT-165(B)、TC-AGENT-268(B)、TC-AGENT-RATES-01(N) | D 其他模块的映射和宿主调用，专用本人入口不授予通用 invoke。X 签名目录、真实禁用、升级和租约撤回 |
| D19 | WSL / 串口 / nettools | M `O/wsl_inventory/mod.rs#collect`，Windows x64 仅显示当前账户有限 WSL 注册名称。U`O/wsl_inventory/tests.rs#r296_wsl_requires_confirmed_registration_and_two_identical_observations` TC-AGENT-090(B) | X Windows 注册、重名和目标替换。无 Worker 执行、启动权限。串口、nettools 不应被登记为已接通能力 |

**别名需复核**　设计 `history.search` 和 `notify.send` 与通用派发实际 `search.history` 和 `notification.send` 不同。文档或日后兼容命令需明确标注，不能自动互授权限。`session.list/get` 是独立操作状态或领取路线，目录访问应查 `session.read_public_directory`。`lsp.rename` 仅对应有独立批准的语义预览。

## 5　11 项数据库策略与实际操作

`O/db_qualification.rs#engine_ro_policies` 是引擎级策略。`W/engine.rs#read` 才能确认独立连接器分派。MySQL 与 MariaDB 同属一个策略项，Presto 和 Trino 同属一个策略项，但实际身份、协议、版本与验收彼此分离。SQLite 为本地测试样板，在详细设计 §6.4 中不计作用户数据库验收。低权限登录、只读事务、固定投影与自由 SQL 是不同等级。策略中列出的 db.explain_readonly、redis.scan 或 hbase.scan_bounded 不能自行产生独立执行入口。

| 策略 | 独立动作与测试入口 | 托管所需材料与边界 |
|---|---|---|
| DB-sqlite | `O/sqlite_object_projection.rs#project` 绑定原工作树静态库和单表。U`O/sqlite_object_projection.rs#sqlite_source_fences_replaced_root_parent_and_sidecars` TC-AGENT-226(B) | H 原文件和父目录、旁路日志、只读 authorizer、锁定与目标替换，禁止以本地文件代替远程矩阵 |
| DB-postgres | `W/postgres.rs#verify_privileges`、`W/postgres.rs#read`，固定列、索引、两表外键、估算与大小分档。 TC-AGENT-051(B)、TC-AGENT-124(B)、TC-AGENT-220(B)、TC-AGENT-242(B) | F/postgres-session.py 已有工作流入口。X 真实版本与受限只读事务、最小角色、超时、取消、重连 |
| DB-mysql | `W/mysql/mod.rs#read` 与 `W/mariadb.rs#approved`，MySQL 有列和索引，MariaDB 仅受限列。U`W/maria_flows.rs#r1066_maria_only_accepts_a_separate_registered_engine_version_and_table_identity` TC-AGENT-052(B)、TC-AGENT-126(B)、TC-AGENT-244(B) | F/mysql-session.py 和 G/scripts/qa-orchestration-mariadb.sh 有工作流入口。X 分开核实用户、实例和取消权限 |
| DB-panweidb | `W/panwei/catalog.rs#query`，集中式限定实例的列投影。U`W/panwei_flows.rs#r1076_panwei_requires_private_dns_exact_release_and_a_complete_physical_identity` TC-AGENT-246(B) | G/scripts/qa-orchestration-panweidb.sh 专用待接。X [专用实例](db-11-r1080.md)、实际版本、服务证书和只读语义 |
| DB-oracle | `W/oracle/transport.rs#read` 经固定 HTTPS 服务读取单表元数据，非桌面直持 Oracle 登录。H`W/oracle_hosted.rs#orchestration_native_oracle_bound_metadata_https_tcps_cancel_and_lock` TC-AGENT-258(B)、TC-AGENT-ORACLE-03(B) | G/scripts/qa-orchestration-oracle.sh 专用待接。X [Oracle 19c 与 TCPS 服务](db-11-r1140.md)、两段身份及取消不确定结果 |
| DB-sqlserver | `W/sqlserver/transport.rs#restricted`、`W/sqlserver/transport.rs#read`，限 SQL Server 2022 Developer。U`W/sqlserver_flows.rs#r1126_sqlserver_requires_private_dns_exact_release_and_a_complete_logical_identity` TC-AGENT-256(B)、TC-AGENT-MSSQL-02(B) | G/scripts/qa-orchestration-sqlserver.sh 专用待接。X [只读库与受限角色](db-11-r1130.md)，不能用连接意向代替服务端只读 |
| DB-starrocks | `W/starrocks/transport.rs#read_one`，4.1.0 单 FE HTTPS 固定表。U`W/starrocks_flows.rs#r1096_starrocks_requires_private_dns_exact_release_and_a_complete_physical_identity` TC-AGENT-250(B) | G/scripts/qa-orchestration-starrocks.sh 专用待接。X [FE 权限与服务端审计](db-11-r1100.md) |
| DB-clickhouse | `W/clickhouse/transport.rs#read_one`，HTTPS 单节点。U`W/clickhouse_flows.rs#r1086_clickhouse_requires_private_dns_exact_release_and_a_complete_physical_identity` TC-AGENT-248(B) | G/scripts/qa-orchestration-clickhouse.sh 专用待接。X [只读身份与资源限制](db-11-r1090.md)，不覆盖原生协议 |
| DB-presto_trino | `W/trino/transport.rs#read` 与 `W/presto/transport.rs#read`，逐一固定协调器与 Hive 对象。U`W/trino_flows.rs#r1106_trino_requires_private_dns_exact_release_and_a_complete_logical_identity` U`W/presto_flows.rs#r1116_presto_requires_private_dns_exact_release_and_a_complete_logical_identity` TC-AGENT-252(B)、TC-AGENT-254(B) | G/scripts 下 qa-orchestration-trino.sh 与 qa-orchestration-presto.sh 专用待接。X [Trino 484](db-11-r1110.md) 和 [PrestoDB 0.300](db-11-r1120.md) 分别核对 |
| DB-redis | `W/redis/mod.rs#read`、`W/redis/counters.rs#read`、`W/redis/hash_flags.rs#read`，单键、计数器、布尔散列、公开枚举成员。 TC-AGENT-053(B)、TC-AGENT-132(B)、TC-AGENT-190(B)、TC-AGENT-208(B) | F/redis-session.py 已有工作流入口。X TLS、服务端命令与键范围 ACL、取消前后目标 |
| DB-hbase | `W/hbase/transport.rs#read`，独立部署的受限 HTTPS 单格或成组布尔 Get。U`W/hbase_flags_flows.rs#r1146_flags_require_an_independent_nonproduction_assignment_and_session_scope` TC-AGENT-139(B)、TC-AGENT-260(B) | F/hbase-session.py 和 Java 策略检查只验证相应传输或策略。G/scripts/qa-orchestration-hbase-flags.sh 专用待接。X 服务身份、原集群、实库 ACL、逐格读取与取消 |

“专用待接”指已存在限定场景脚本，取样时未在 `.github/workflows` 找到对应调用。脚本在可信环境可由获授权人员单独执行。若需工作流证据，还需显式、隔离且只在授权时启用的步骤。普通 runner 不应继承厂商账号、服务端证书或部署凭据。断开客户端本身不足以断定服务端取消成功。

## 6　42 个 Agent 预设

来源为 `O/adapters.rs#agent_catalog` → `O/dispatch_cmd.rs#agent.catalog` → `A/FleetAgentCapabilities.tsx#FleetAgentCapabilities`。能力显示与可调度资格分别核对 `O/supervisor_actors.rs#resolve_provider_model`、`O/acp_peer.rs#for_plan`、`O/pty_catalog.rs#plan`、`O/managed_pty/mod.rs#start`。表中等级和声明反映源码。运行态需另有签发配置、版本、受信程序、租约及授权，裸 ID 不保证可以启动。

PTY 对应每一项共用 U`O/managed_pty/tests.rs#r119_each_of_the_37_pty_catalog_ids_requires_a_distinct_host_selection` 及 H`O/managed_pty/hosted.rs#orchestration_native_pty_dispatch_reads_reviews_and_exits_without_host_lease`，TC-AGENT-048(B)、TC-AGENT-061(B)、TC-AGENT-084(B)、TC-AGENT-145(B)、TC-AGENT-197(B)、TC-AGENT-255(B) 仅覆盖通用交互或选择。专用前缀需 Linux 主机固定清单、程序与 CLI 的独立摘要、原计划唯一 pty.review 授权及每次输入复审。逐项分别保存可执行程序、版本、环境权限、输入和退出证据。没有据此认定任一未核验预设已取得运行资格。

| 序号 | 预设 | 等级 | 传输 | 声明 | 裸 ID 边界 | 独立检查 |
|---|---|---|---|---|---|---|
| P01 | claude-code | tier1 | stream_json | supported | managed_prerequisites | Claude Code，核对 stream-json 权限及不可恢复断流 TC-AGENT-143(B) |
| P02 | codex | tier1 | json_rpc | supported | managed_prerequisites | Codex，核对 JSON-RPC 请求、账户与逐轮回复 TC-AGENT-141(B)、TC-AGENT-229(B) |
| P03 | acp-gemini | tier1 | acp_v1 | supported | managed_prerequisites | ACP · Gemini，v1 驻留与原会话权限，另有专用 Gemini 本人入口 TC-AGENT-131(B)、TC-AGENT-151(B) |
| P04 | acp-v2-preview | tier2 | acp_v2 | unverified | not_dispatchable | 裸 ID 明拒，另选 acp-v2，不能移用其受信配置 TC-AGENT-047(B)、TC-AGENT-121(B) |
| P05 | builtin-llm | tier1 | builtin | supported | local_inspection | Taomni Built-in，本地检查，不计作真实外部提供方 TC-AGENT-023(N) |
| P06 | aider | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:aider`，需该程序独立证据 |
| P07 | amp | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:amp`，需该程序独立证据 |
| P08 | augment | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:augment`，需该程序独立证据 |
| P09 | cline | tier3 | pty | unverified | not_dispatchable | 另批 `pty:cline`。Linux x86_64 的 3.0.65 另有 `O/cline_probe/mod.rs#execute` 离线 ACP v1 探测，TC-AGENT-270(B)、TC-AGENT-CLINE-01(N) 不证明真实推理 |
| P10 | continue | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:continue`，需该程序独立证据 |
| P11 | copilot-cli | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:copilot-cli`，需该程序独立证据 |
| P12 | cody | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:cody`，需该程序独立证据 |
| P13 | cursor-agent | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:cursor-agent`，需该程序独立证据 |
| P14 | devin-cli | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:devin-cli`，需该程序独立证据 |
| P15 | droid | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:droid`，需该程序独立证据 |
| P16 | goose | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:goose`，需该程序独立证据 |
| P17 | junie | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:junie`，需该程序独立证据 |
| P18 | kilo-code | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:kilo-code`，需该程序独立证据 |
| P19 | kiro | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:kiro`，需该程序独立证据 |
| P20 | mentat | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:mentat`，需该程序独立证据 |
| P21 | opencode | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:opencode`，需该程序独立证据 |
| P22 | openhands | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:openhands`，需该程序独立证据 |
| P23 | plandex | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:plandex`，需该程序独立证据 |
| P24 | q-cli | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:q-cli`，需该程序独立证据 |
| P25 | qwen-code | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:qwen-code`，需该程序独立证据 |
| P26 | roo-code | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:roo-code`，需该程序独立证据 |
| P27 | sweep | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:sweep`，需该程序独立证据 |
| P28 | swe-agent | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:swe-agent`，需该程序独立证据 |
| P29 | tabby-agent | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:tabby-agent`，需该程序独立证据 |
| P30 | trae | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:trae`，需该程序独立证据 |
| P31 | windsurf-cli | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:windsurf-cli`，需该程序独立证据 |
| P32 | zed-agent | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:zed-agent`，需该程序独立证据 |
| P33 | mistral-vibe | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:mistral-vibe`，需该程序独立证据 |
| P34 | deepseek-coder | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:deepseek-coder`，需该程序独立证据 |
| P35 | kimi-cli | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:kimi-cli`，需该程序独立证据 |
| P36 | glm-code | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:glm-code`，需该程序独立证据 |
| P37 | minimax-agent | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:minimax-agent`，需该程序独立证据 |
| P38 | doubao-code | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:doubao-code`，需该程序独立证据 |
| P39 | tongyi-lingma | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:tongyi-lingma`，需该程序独立证据 |
| P40 | baidu-comate | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:baidu-comate`，需该程序独立证据 |
| P41 | tencent-codebuddy | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:tencent-codebuddy`，需该程序独立证据 |
| P42 | custom-pty | tier3 | pty | unverified | not_dispatchable | 仅另批 `pty:custom-pty`，需该程序独立证据 |

## 7　更新台账与复验办法

1. **修正快照时点。** 原终审 §2 AC-01、AC-17 的 v21 属较早阶段，当前版本需复核 `O/store/schema.rs#ORCHESTRATION_SCHEMA_VERSION`。升级应对实际支持的源版本逐个检验重复执行和清除授权。原 §3 中“自动解析项目与依赖”和“跨文件重命名”需分别注明已有的单入口头依赖发现、多个已选入口间共享头文件检查及只读预览。其余一般索引、写入仍属 D。
2. **拆分开关和操作。** 交付计划旧动作表中“其他 7 类数据库”和 Redis 两项列表已不足以表示当前读能力。按 §5 拆为已有固定读取、仍缺通用访问、待接托管环境和需真实账号的状态。现有通用 G 返回 ToolUnavailable 不直接否定独立 W、M 子集。旧会话调用也不能替代可撤销独立身份。
3. **保留测试分类。** 当前各模式数量由下述检查从用例文件和登记表读取。同一 ID 的 B 和 N 需独立取证。单独的 Rust 原生场景、CLI 契约、mobile 和签名测试另计。每次执行均需核对源 SHA、实际选择、用例摘要、构建、平台、能力、原始日志与收据，缺少或失配时保持待验。
4. **执行轻量一致性核对。** 在仓库根调用 `python3 -B scripts/check-orchestration-coverage.py`。脚本只读比较 TASK、AC、各域、引擎、Scope、预设、测试符号及 QA 表头和登记，不读取真实配置或凭据。它检查文本与结构，不能发现全部条件编译差异、签名真伪、调用是否真的发生或实机验收结果。设计、命令、测试或 YAML 表头改变时应先核对变更含义，再更新表与脚本。 在仓库根运行 `python3 -B scripts/test_orchestration_coverage.py` 可复核反向映射、声明模式及负例。
