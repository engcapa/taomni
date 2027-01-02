//! Taomni Agent Orchestration Platform core runtime.

mod acp_activity;
pub mod acp_actor;
pub(crate) mod acp_document;
mod acp_peer;
mod acp_permission_options;
mod actor_event_cursor;
pub mod actor_io;
mod actor_process;
pub mod adapters;
mod admission;
pub mod approval;
mod authority;
pub mod automation;
mod automation_budget;
pub mod automation_loop;
mod automation_management;
pub mod automation_rt;
pub mod backup_domain;
mod billing_admission;
mod billing_ceiling;
mod billing_identity;
pub(crate) mod billing_receipts;
mod budget_actor_recovery;
mod budget_adjustments;
mod budget_carry;
mod budget_commands;
#[cfg(test)]
mod budget_cycle_tests;
mod budget_cycles;
mod budget_history;
mod budget_reconcile;
mod budget_scope;
pub mod budget_store;
mod budget_turn;
mod budget_warning;
pub mod cc_actor;
mod cc_frame;
mod checkpoint_git;
mod checkpoint_publication;
pub(crate) use checkpoint_publication::artifacts as artifact_retirement;
pub mod checkpoints;
pub(crate) mod cli_history;
pub mod cli_install;
#[cfg(all(test, target_os = "linux"))]
mod cli_test;
mod cline_probe;
pub mod codex_actor;
mod command_authority;
pub mod contract;
pub mod controlled_exec;
pub(crate) mod cost_report;
pub mod db_qualification;
pub mod db_qualification_probes;
mod delegate_authority;
pub mod delegate_mcp;
mod delegate_plan;
mod delegate_server;
pub mod diff_review;
mod directory_identity;
pub mod dispatch;
#[cfg(test)]
mod dispatch_all_commands_tests;
mod dispatch_cmd;
mod dispatch_ext;
mod dispatch_recovery;
#[cfg(unix)]
pub(crate) mod document_undo;
mod docx_projection;
mod docx_read;
pub mod domain_auth;
pub mod domain_dispatch;
mod domain_dispatch_p2;
mod domain_download;
pub mod domain_exec;
pub mod domain_gates;
pub mod domain_p2;
mod domain_replay;
pub mod effects;
pub mod executor;
mod feed_links;
pub(crate) mod file_stat;
mod fleet_search;
pub mod gates;
mod git_branch_read;
pub mod github_pr;
mod grant_lineage;
pub mod handoff;
mod handoff_release;
pub mod handoff_rt;
pub(crate) mod history_index;
mod host_probe;
mod https_route;
mod interface_inventory;
pub mod ipc;
mod json_fields;
mod launch_admission;
mod lease_renewal;
#[cfg(target_os = "linux")]
mod linux_sandbox;
#[cfg(unix)]
mod listener;
pub mod listener_win;
pub(crate) mod live_reads;
#[cfg(target_os = "linux")]
mod local;
mod local_archive;
mod local_document;
pub(crate) mod local_notice;
pub(crate) mod local_ocr;
pub(crate) mod local_voice;
pub(crate) mod local_workbook;
pub mod mailbox;
#[cfg(target_os = "linux")]
pub(crate) mod managed_pty;
mod mcp_recovery;
mod mobile_handover;
pub(crate) mod model_artifacts;
#[cfg(target_os = "linux")]
pub(crate) mod model_gateway;
mod owner_inventory;
#[cfg(all(test, target_os = "linux"))]
mod p0a_tests;
mod p3_dispatch;
pub mod p3_external_mcp;
pub mod p3_external_mcp_rpc;
mod p3_external_mcp_write;
pub mod p3_im_bridge;
#[cfg(test)]
mod p3_mcp_tests;
pub mod p3_settings;
pub mod p3_ssh_env;
mod p3_ssh_exec_store;
pub mod p3_ssh_transport;
#[cfg(test)]
mod p3_tests;
pub(crate) mod personal_mail;
mod picker_input;
mod plan_continuation;
mod plans;
pub(crate) mod plugin_activation;
pub mod plugin_bridge;
mod plugin_rates;
pub mod policy;
mod portable_handoff;
mod portable_source;
mod pr_delivery;
mod pr_poll;
mod pr_revision;
mod preview_server;
mod pricing_authority;
mod pricing_fetch;
mod pricing_journal;
mod pricing_table;
#[cfg(test)]
mod protocol_vectors_tests;
#[cfg(target_os = "linux")]
pub(crate) mod provider_accounts;
mod provider_guard;
#[cfg(target_os = "linux")]
mod provider_home;
mod provider_label;
mod provider_private;
mod pty_catalog;
#[cfg(test)]
mod r31_authorization_tests;
#[cfg(test)]
mod r3_regression_tests;
#[cfg(test)]
mod r40_authorization_tests;
#[cfg(test)]
mod r4_p0_auth_handoff_tests;
#[cfg(test)]
mod r4_p0_tests;
#[cfg(test)]
mod r4_p0_worktree_ssh_tests;
#[cfg(test)]
mod r4_p0_worktree_tests;
#[cfg(test)]
mod r4_p1_exec_tests;
#[cfg(test)]
mod r4_p1_p3_domain_tests;
#[cfg(test)]
mod r4_p1_usage_race_tests;
#[cfg(test)]
mod r5_p0_dag_integrity_tests;
#[cfg(test)]
mod r5_p0_domain_auth_tests;
#[cfg(test)]
mod r5_p0_mcp_delegate_tests;
#[cfg(test)]
mod r5_p0_ssh_handoff_tests;
#[cfg(test)]
mod r5_p1_usage_ssh_prod_tests;
#[cfg(test)]
mod r5_regression_tests;
pub mod races;
#[cfg(all(test, target_os = "linux"))]
mod recovery_tests;
mod resume_enqueue;
pub(crate) mod retention;
pub mod reviews;
mod revision_budget;
mod run_budget;
pub mod scheduler;
pub mod schema_export;
mod search_projection;
mod serial_inventory;
pub mod service;
pub mod service_client;
mod session_grants;
pub mod spike;
mod sqlite_object_projection;
pub(crate) mod sqlite_object_service;
mod sqlite_readonly;
pub mod store;
pub mod supervisor;
mod supervisor_actors;
mod supervisor_context;
mod supervisor_events;
mod supervisor_launch;
mod supervisor_lease;
pub mod supervisor_loop;
mod terminal_waits;
pub mod usage;
mod usage_codex;
pub(crate) mod usage_import;
pub mod usage_ledger;
mod usage_pricing_cmd;
#[cfg(test)]
mod usage_pricing_tests;
mod usage_reconcile;
mod usage_scan_io;
mod usage_scan_jobs;
pub mod usage_scanner;
mod webhook_delivery;
#[cfg(test)]
mod wire_flows_tests;
#[cfg(target_os = "linux")]
mod worker_authority;
pub(crate) mod worker_sessions;
pub mod worktree_mgr;
pub mod worktrees;
mod writer_lease;
mod wsl_inventory;

pub use service::{OrchestrationClient, OrchestrationService};
