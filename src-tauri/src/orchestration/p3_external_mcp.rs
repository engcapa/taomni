//! P3 TASK-24c: External MCP Server & Grant Isolation (AC-16 / V-16 / §14.4).
//!
//! Security & isolation invariants:
//! - Independent toggle `external_mcp_enabled` (default OFF).
//! - Independent loopback HTTP listener (`127.0.0.1:<port>`), separate from internal `cc_bridge/mcp_http`
//!   and separate from internal UDS/named-pipe IPC, with dedicated audience `"external-mcp"` and
//!   `PrincipalRole::ExternalMcp`.
//! - Modes restricted strictly to `read_only` (default) or `supervised` (hard-rejects `auto`/`full`).
//! - Explicit non-empty `resource_scope` (`allowedRunIds` and/or `allowedProjectRoots`, no wildcards).
//! - Hard TTL cap: ≤ 7 days (`MAX_EXTERNAL_MCP_TTL_MS = 7 * 86_400_000`), SHA-256 hashed bearer tokens,
//!   immediate revocation (`revoked_at_ms`), expiry rejection, and Vault lock blocking (`423`).
//! - Hard-blocked from internal orchestration control (`worker.stop`, `run.archive`, `run.approve`,
//!   `approval.decide`, `gate.resolve`, `delegate_task`), plugin invoke, and arbitrary CLI.
//! - `supervised` mutating proposals NEVER execute directly — they only create Core SQLite `person_only`
//!   approval tickets that can ONLY be decided by trusted human UI!

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::p3_settings::require_desktop_human;
use super::scheduler::{store_err, store_msg_err};
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use axum::http::StatusCode;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub const MAX_EXTERNAL_MCP_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000; // 7 days hard cap
pub const DEFAULT_EXTERNAL_MCP_TTL_MS: i64 = 24 * 60 * 60 * 1000; // 1 day

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpResourceScope {
    #[serde(default)]
    pub allowed_run_ids: Vec<String>,
    #[serde(default)]
    pub allowed_project_roots: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpGrantInput {
    pub subject: String,
    #[serde(default = "default_read_only")]
    pub mode: String, // "read_only" | "supervised"
    pub resource_scope: ExternalMcpResourceScope,
    #[serde(default)]
    pub ttl_ms: Option<i64>,
}

fn default_read_only() -> String {
    "read_only".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedExternalMcpGrant {
    pub grant_id: String,
    pub subject: String,
    pub mode: String,
    pub resource_scope: ExternalMcpResourceScope,
    pub expires_at_ms: i64,
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn validate_resource_scope(scope: &ExternalMcpResourceScope) -> Result<(), OrchestrationError> {
    if scope.allowed_run_ids.is_empty() && scope.allowed_project_roots.is_empty() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.mcpResourceScopeRequired",
        ));
    }
    for r in &scope.allowed_run_ids {
        let t = r.trim();
        if t.is_empty() || t == "*" || t.contains('*') {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.mcpWildcardScopeDenied",
            ));
        }
    }
    for p in &scope.allowed_project_roots {
        let t = p.trim();
        if t.is_empty()
            || t == "*"
            || t.contains('*')
            || t.contains("..")
            || !Path::new(t).is_absolute()
        {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.mcpProjectRootInvalid",
            ));
        }
    }
    Ok(())
}

impl OrchestrationStore {
    pub fn create_external_mcp_grant(
        &mut self,
        principal: &AuthenticatedPrincipal,
        input: &ExternalMcpGrantInput,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        if !self.load_p3_switches().external_mcp_enabled {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.p3ExternalMcpDisabled",
            ));
        }
        if input.subject.trim().is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.missingField",
            ));
        }
        let mode = input.mode.trim();
        if !matches!(mode, "read_only" | "supervised") {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.mcpModeUnsupported",
            ));
        }
        validate_resource_scope(&input.resource_scope)?;
        let ttl_ms = input.ttl_ms.unwrap_or(DEFAULT_EXTERNAL_MCP_TTL_MS);
        if ttl_ms <= 0 || ttl_ms > MAX_EXTERNAL_MCP_TTL_MS {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.mcpTtlExceedsSevenDays",
            ));
        }

        let grant_id = format!("mcpg-{}", uuid::Uuid::new_v4().simple());
        let raw_token = format!(
            "taomni_mcp_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let token_hash = hash_token(&raw_token);
        let scope_json =
            serde_json::to_string(&input.resource_scope).unwrap_or_else(|_| "{}".into());
        let expires_at_ms = now + ttl_ms;

        self.conn
            .execute(
                "INSERT INTO p3_external_mcp_grants
                 (grant_id, token_hash, subject, mode, resource_scope_json, expires_at_ms, revoked_at_ms, created_at_ms, created_generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8)",
                params![
                    grant_id,
                    token_hash,
                    input.subject.trim(),
                    mode,
                    scope_json,
                    expires_at_ms,
                    now,
                    self.generation
                ],
            )
            .map_err(|e| store_err("insert external mcp grant", e))?;

        let seq = self
            .append_event(
                None,
                &grant_id,
                1,
                "p3.mcp.grant_created",
                &json!({
                    "grantId": grant_id,
                    "subject": input.subject.trim(),
                    "mode": mode,
                    "expiresAtMs": expires_at_ms,
                    "actor": principal.subject
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;

        Ok((
            json!({
                "grantId": grant_id,
                "token": raw_token,
                "tokenOnce": true,
                "subject": input.subject.trim(),
                "mode": mode,
                "resourceScope": input.resource_scope,
                "expiresAtMs": expires_at_ms
            }),
            seq,
        ))
    }

    pub fn revoke_external_mcp_grant(
        &mut self,
        principal: &AuthenticatedPrincipal,
        grant_id: &str,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        let updated = self
            .conn
            .execute(
                "UPDATE p3_external_mcp_grants SET revoked_at_ms = COALESCE(revoked_at_ms, ?2) WHERE grant_id = ?1",
                params![grant_id, now],
            )
            .map_err(|e| store_err("revoke external mcp grant", e))?;
        if updated == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.mcpGrantNotFound",
            ));
        }
        let seq = self
            .append_event(
                None,
                grant_id,
                2,
                "p3.mcp.grant_revoked",
                &json!({ "grantId": grant_id, "actor": principal.subject }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((json!({ "grantId": grant_id, "revoked": true }), seq))
    }

    pub fn list_external_mcp_grants(&self) -> Result<Value, OrchestrationError> {
        let now = super::store::now_ms();
        let current_gen = self.generation.clone();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT grant_id, subject, mode, resource_scope_json, expires_at_ms, revoked_at_ms, created_at_ms, created_generation
                 FROM p3_external_mcp_grants ORDER BY created_at_ms DESC",
            )
            .map_err(|e| store_err("list mcp grants", e))?;
        let rows: Vec<Value> = stmt
            .query_map([], |r| {
                let scope_raw: String = r.get(3)?;
                let scope: Value = serde_json::from_str(&scope_raw).unwrap_or(Value::Null);
                let expires_at_ms: i64 = r.get(4)?;
                let revoked_at_ms: Option<i64> = r.get(5)?;
                let created_generation: String = r.get(7)?;
                let active = revoked_at_ms.is_none()
                    && expires_at_ms > now
                    && !created_generation.is_empty()
                    && created_generation == current_gen;
                Ok(json!({
                    "grantId": r.get::<_, String>(0)?,
                    "subject": r.get::<_, String>(1)?,
                    "mode": r.get::<_, String>(2)?,
                    "resourceScope": scope,
                    "expiresAtMs": expires_at_ms,
                    "revokedAtMs": revoked_at_ms,
                    "createdAtMs": r.get::<_, i64>(6)?,
                    "active": active
                }))
            })
            .map_err(|e| store_err("map mcp grants", e))?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "grants": rows }))
    }

    pub fn verify_external_mcp_token(
        &self,
        token: &str,
        now: i64,
    ) -> Result<VerifiedExternalMcpGrant, (StatusCode, &'static str)> {
        if !self.load_p3_switches().external_mcp_enabled {
            return Err((StatusCode::FORBIDDEN, "p3_external_mcp_disabled"));
        }
        let token_hash = hash_token(token);
        let row: Option<(String, String, String, String, i64, Option<i64>, String)> = self
            .conn
            .query_row(
                "SELECT grant_id, subject, mode, resource_scope_json, expires_at_ms, revoked_at_ms, created_generation
                 FROM p3_external_mcp_grants WHERE token_hash = ?1",
                [&token_hash],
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
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?;
        let Some((
            grant_id,
            subject,
            mode,
            scope_raw,
            expires_at_ms,
            revoked_at_ms,
            created_generation,
        )) = row
        else {
            return Err((StatusCode::UNAUTHORIZED, "invalid_mcp_token"));
        };
        if revoked_at_ms.is_some() {
            return Err((StatusCode::UNAUTHORIZED, "grant_revoked"));
        }
        if created_generation.is_empty() || created_generation != self.generation {
            return Err((StatusCode::UNAUTHORIZED, "grant_generation_mismatch"));
        }
        if now >= expires_at_ms {
            return Err((StatusCode::UNAUTHORIZED, "grant_expired"));
        }
        let resource_scope: ExternalMcpResourceScope =
            serde_json::from_str(&scope_raw).unwrap_or_default();
        Ok(VerifiedExternalMcpGrant {
            grant_id,
            subject,
            mode,
            resource_scope,
            expires_at_ms,
        })
    }
}

/// Independent loopback-only External MCP HTTP server (`127.0.0.1:<port>`).
pub struct ExternalMcpServer {
    addr: SocketAddr,
    cancel: CancellationToken,
    handle: tokio::task::JoinHandle<()>,
}

impl ExternalMcpServer {
    /// Start an independent External MCP HTTP server strictly bound to loopback `127.0.0.1`,
    /// serving BOTH standard MCP JSON-RPC 2.0 (`/mcp`) and `/mcp/v1/call`.
    pub async fn start_loopback(
        service: Arc<OrchestrationService>,
        port: u16,
    ) -> Result<Self, OrchestrationError> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.externalMcpBindFailed",
                )
            })?;
        let addr = listener.local_addr().map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.externalMcpBindFailed",
            )
        })?;
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let app = super::p3_external_mcp_rpc::build_external_mcp_router(service);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move { cancel_bg.cancelled().await })
                .await;
        });
        Ok(Self {
            addr,
            cancel,
            handle,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(self) {
        self.cancel.cancel();
        self.handle.abort();
    }
}
