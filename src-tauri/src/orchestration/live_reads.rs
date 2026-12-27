//! Bounded reads of existing desktop sessions. No connection strings, shell or raw SQL.
//! Session content is never placed in an orchestration receipt or replayed across reconnects.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::req_str;
use super::service::OrchestrationService;
use crate::database::{DbHandle, DbSession};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{io::AsyncReadExt, sync::RwLock};

type Sessions<T> = Weak<RwLock<HashMap<String, Arc<T>>>>;

#[derive(Clone)]
pub(crate) struct LiveReads {
    pub db: Sessions<DbSession>,
    pub storage: Sessions<crate::objectstorage::ObjectStorageSession>,
    pub sftp: Sessions<crate::filebrowser::sftp::ActiveSftp>,
    pub lsp: Weak<crate::lsp::LspManager>,
    pub dap: Weak<crate::dap::DapManager>,
    pub vault: Weak<crate::vault::Vault>,
    pub proxy_db: Option<std::path::PathBuf>,
    pub settings_proxy_path: std::path::PathBuf,
}

pub(super) fn matches_request(req: &OrchestrationRequest) -> bool {
    req.command == "domain.execute"
        && req.params.get("targetSessionId").is_some()
        && match req.params["action"].as_str() {
            Some("db.list_tables" | "db.describe_table") => !req.params["engine"]
                .as_str()
                .unwrap_or("")
                .eq_ignore_ascii_case("sqlite"),
            Some(
                "redis.info_readonly"
                | "sftp.read"
                | "lsp.diagnostics"
                | "lsp.symbols"
                | "storage.list_buckets"
                | "storage.list_objects"
                | "storage.head_object"
                | "storage.get"
                | "sftp.list"
                | "dap.threads"
                | "session.grant.status"
                | "session.grant.revoke",
            ) => true,
            _ => false,
        }
}

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.sessionReadUnavailable",
    )
}
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sessionBindingRequired",
    )
}

async fn session<T>(sessions: &Sessions<T>, id: &str) -> Result<Arc<T>, OrchestrationError> {
    let map = sessions.upgrade().ok_or_else(unavailable)?;
    map.read().await.get(id).cloned().ok_or_else(unavailable)
}

impl OrchestrationService {
    pub(super) fn read_live_session(
        &self,
        principal: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        epoch: u64,
    ) -> Result<(u64, Value), OrchestrationError> {
        let action = req_str(&req.params, "action")?;
        super::domain_p2::check_hard_forbidden_action(&action, &req.params)?;
        if principal.role == super::contract::PrincipalRole::Worker {
            return self.commit_session_grant_state(epoch, false, |store, grants| {
                super::admission::authorize(store, principal, req)?;
                if self.is_vault_locked() || self.is_frozen() || self.vault_epoch() != epoch {
                    return Err(denied());
                }
                let now = super::store::now_ms();
                super::session_grants::authorize_version(store, principal, epoch, now)?;
                let result = grants.take(principal, &req.params, epoch, now)?;
                let seq = store
                    .append_event(
                        principal.run_id.as_deref(),
                        &principal.subject,
                        1,
                        "domain.session.consumed",
                        &json!({"action":"redis.info_readonly"}),
                        now,
                    )
                    .map_err(|e| super::scheduler::store_msg_err(&e))?;
                Ok((seq, result))
            });
        }
        let check = || {
            if self.is_vault_locked() || epoch != self.vault_epoch() || self.is_frozen() {
                return Err(OrchestrationError::new(
                    ErrorCode::VaultLocked,
                    false,
                    "orch.error.vaultLocked",
                ));
            }
            if !super::domain_auth::is_desktop_human(principal)
                || principal.channel != "desktop:main"
                || req.params["humanConfirmed"] != true
                || req.params.get("boundSessionId").is_some()
                || req.params.get("activeUiTabSessionId").is_some()
            {
                return Err(denied());
            }
            Ok(())
        };
        check()?;
        super::admission::authorize(&*self.store_guard()?, principal, req)?;
        if matches!(
            action.as_str(),
            "session.grant.status" | "session.grant.revoke"
        ) {
            let revoke = action == "session.grant.revoke";
            return self.commit_session_grant_state(epoch, revoke, |store, grants| {
                check()?;
                super::admission::authorize(store, principal, req)?;
                let now = super::store::now_ms();
                let result = grants.status_or_revoke(store, &req.params, epoch, now, revoke)?;
                let seq = if revoke {
                    store.append_event(
                        req.params["grantRunId"].as_str(), &principal.subject, 1,
                        "domain.session.revoked",
                        &json!({"dispatchId":req.params["grantDispatchId"],"revoked":result["revoked"]}),
                        now,
                    ).map_err(|e| super::scheduler::store_msg_err(&e))?
                } else { store.watermark_seq().map_err(|e| super::scheduler::store_msg_err(&e))? };
                Ok((seq, result))
            });
        }
        if req.params.get("grantDispatchId").is_some() && action != "redis.info_readonly" {
            // Sensitive data requires separately approved egress projections.
            // No implicit release of live desk contents into an Agent.
            return Err(denied());
        }
        let hosts = self.live_reads.clone().ok_or_else(unavailable)?;
        let params = req.params.clone();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        // Do not retain the writer mutex while waiting on any session.
        let task = tauri::async_runtime::spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(5), hosts.read(&params))
                .await
                .unwrap_or_else(|_| Err(unavailable()));
            let _ = sender.send(result);
        });
        let result = receiver
            .recv_timeout(Duration::from_secs(6))
            .map_err(|_| {
                task.abort();
                unavailable()
            })??;
        if result.to_string().len() > 128 * 1024 {
            return Err(unavailable());
        }
        let grant = req.params.get("grantDispatchId").is_some();
        let seq = self.commit_session_grant_state(epoch, false, |store, grants| {
            check()?;
            super::admission::authorize(store, principal, req)?;
            if grant {
                grants.grant(
                    store,
                    &req.params,
                    &result,
                    &req.request_id,
                    epoch,
                    super::store::now_ms(),
                )?;
            }
            store
                .append_event(
                    None,
                    &principal.subject,
                    1,
                    "domain.session.read",
                    &json!({"action":action,"grantDispatchId":req.params["grantDispatchId"]}),
                    super::store::now_ms(),
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))
        })?;
        Ok((seq, result))
    }
}

impl LiveReads {
    async fn read(&self, p: &Value) -> Result<Value, OrchestrationError> {
        let id = req_str(p, "targetSessionId")?;
        let action = req_str(p, "action")?;
        match action.as_str() {
            "db.list_tables" | "db.describe_table" | "redis.info_readonly" => {
                let db = session(&self.db, &id).await?;
                let engine = match &db.handle {
                    DbHandle::MySql(_) => "mysql",
                    DbHandle::Postgres(_) => "postgres",
                    DbHandle::Oracle(_) => "oracle",
                    DbHandle::PanWeiDB(_) => "panweidb",
                    DbHandle::SqlServer(_) => "sqlserver",
                    DbHandle::StarRocks(_) => "starrocks",
                    DbHandle::ClickHouse(_) => "clickhouse",
                    DbHandle::Presto(_) => "presto_trino",
                    DbHandle::Redis(_) => "redis",
                };
                if p["engine"] != engine || p.get("sql").is_some() {
                    return Err(denied());
                }
                super::db_qualification::authorize_db_operation(engine, &action, None, None)?;
                if let DbHandle::Redis(conn) = &db.handle {
                    let mut conn = conn.lock().await.clone();
                    let info: String = redis::cmd("INFO")
                        .arg("server")
                        .query_async(&mut conn)
                        .await
                        .map_err(|_| unavailable())?;
                    let version = info
                        .lines()
                        .find_map(|s| s.strip_prefix("redis_version:"))
                        .ok_or_else(unavailable)?;
                    if !session_is_current(&self.db, &id, &db).await {
                        return Err(denied());
                    }
                    return Ok(json!({"engine":engine,"version":version}));
                }
                let ident = |key: &str| -> Result<Option<String>, OrchestrationError> {
                    match p.get(key) {
                        None => Ok(None),
                        Some(Value::String(s))
                            if !s.is_empty()
                                && s.len() <= 128
                                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
                        {
                            Ok(Some(s.clone()))
                        }
                        _ => Err(denied()),
                    }
                };
                if action == "db.describe_table" {
                    let table = ident("table")?.ok_or_else(denied)?;
                    let mut columns = db
                        .catalog_columns(ident("schema")?, table, ident("catalog")?)
                        .await
                        .map_err(|_| unavailable())?;
                    let truncated = columns.len() > 200;
                    columns.truncate(200);
                    // Defaults can contain arbitrary expressions or secret
                    // literals. Keep only the fixed schema projection here.
                    let result: Vec<_> = columns
                        .into_iter()
                        .map(|col| {
                            json!({
                                "name": col.name, "type": col.type_name, "nullable": col.nullable,
                                "primaryKey": col.primary_key,
                            })
                        })
                        .collect();
                    if !session_is_current(&self.db, &id, &db).await {
                        return Err(denied());
                    }
                    return Ok(json!({"engine":engine,"columns":result,"truncated":truncated}));
                }
                let mut tables = db
                    .catalog_tables(ident("schema")?, ident("catalog")?)
                    .await
                    .map_err(|_| unavailable())?;
                let truncated = tables.len() > 200;
                tables.truncate(200);
                if !session_is_current(&self.db, &id, &db).await {
                    return Err(denied());
                }
                Ok(json!({"engine":engine,"tables":tables,"truncated":truncated}))
            }
            "storage.list_buckets"
            | "storage.list_objects"
            | "storage.head_object"
            | "storage.get" => {
                let client = session(&self.storage, &id).await?;
                let result = tokio::select! {
                    _=client.cancel.cancelled()=>Err(unavailable()),
                    value=async {
                        if action=="storage.list_buckets" {
                            let mut buckets=client.list_buckets().await.map_err(|_|unavailable())?;
                            let truncated=buckets.len()>100;
                            buckets.truncate(100);
                            Ok(json!({"buckets":buckets,"truncated":truncated}))
                        } else {
                            let bucket=req_str(p,"bucket")?;
                            if bucket.is_empty() || bucket.len()>128 || !bucket.bytes().all(|b|b.is_ascii_alphanumeric()||b".-_".contains(&b)) {return Err(denied())}
                            if action == "storage.list_objects" {
                                let prefix=p["prefix"].as_str().unwrap_or("");
                                if prefix.len()>1024 || prefix.contains(char::is_control) {return Err(denied())}
                                let page=client.list_objects(&bucket,prefix,None,100).await.map_err(|_|unavailable())?;
                                return Ok(json!(page));
                            }
                            let key = req_str(p,"key")?;
                            if !safe_object_key(&key) {return Err(denied())}
                            if action == "storage.head_object" {
                                let metadata = client.head_object(&bucket,&key).await.map_err(|_|unavailable())?;
                                return Ok(json!({"size":metadata.size,"contentType":metadata.content_type,"lastModified":metadata.last_modified}));
                            }
                            // Fixed tiny text preview; do not download to a file,
                            // send to an Agent, presign or expose storage credentials.
                            let bytes = client.get_object_bounded(&bucket,&key,16384).await.map_err(|_|unavailable())?;
                            let content = String::from_utf8(bytes).map_err(|_|denied())?;
                            if content.contains('\0') {return Err(denied())}
                            Ok(json!({"content":super::executor::EphemeralSecretFilter::new(0,vec![]).redact(&content)}))
                        }
                    }=>value
                }?;
                if !session_is_current(&self.storage, &id, &client).await {
                    return Err(denied());
                }
                Ok(result)
            }
            "dap.threads" => {
                let count = self
                    .dap
                    .upgrade()
                    .ok_or_else(unavailable)?
                    .orchestration_thread_count(&id)
                    .await
                    .map_err(|_| unavailable())?;
                Ok(json!({"threadCount":count}))
            }
            "sftp.list" => {
                // Existing SFTP subsystem only; never reconnect or use shell/SCP.
                let client = session(&self.sftp, &id).await?;
                if p.get("path").is_some() || !client.home.starts_with('/') {
                    return Err(denied());
                }
                let guard = client.sftp.lock().await;
                let sftp = guard.as_ref().ok_or_else(unavailable)?;
                let mut entries = Vec::new();
                let mut truncated = false;
                for entry in sftp
                    .read_dir(client.home.clone())
                    .await
                    .map_err(|_| unavailable())?
                {
                    let name = entry.file_name();
                    let attrs = entry.metadata();
                    if !safe_leaf(&name) || (!attrs.is_regular() && !attrs.is_dir()) {
                        continue;
                    }
                    if entries.len() >= 200 {
                        truncated = true;
                        break;
                    }
                    entries.push(json!({"name":name,"directory":attrs.is_dir(),"size":attrs.size}));
                }
                drop(guard);
                if !session_is_current(&self.sftp, &id, &client).await {
                    return Err(denied());
                }
                Ok(json!({"entries":entries,"truncated":truncated}))
            }
            "lsp.diagnostics" | "lsp.symbols" => {
                let root = std::fs::canonicalize(req_str(p, "repoRoot")?).map_err(|_| denied())?;
                let path =
                    std::fs::canonicalize(root.join(req_str(p, "path")?)).map_err(|_| denied())?;
                if !path.is_file() || !path.starts_with(&root) {
                    return Err(denied());
                }
                self.lsp
                    .upgrade()
                    .ok_or_else(unavailable)?
                    .inspect_document(
                        id,
                        root.to_str().ok_or_else(denied)?.to_owned(),
                        path.to_str().ok_or_else(denied)?.to_owned(),
                        action == "lsp.symbols",
                    )
                    .await
                    .map_err(|_| unavailable())
            }
            "sftp.read" => {
                // Use the existing SFTP subsystem only. Never fall back to shell-based SCP.
                let client = session(&self.sftp, &id).await?;
                let leaf = req_str(p, "path")?;
                if !safe_leaf(&leaf) || !client.home.starts_with('/') {
                    return Err(denied());
                }
                let path = format!("{}/{}", client.home.trim_end_matches('/'), leaf);
                let guard = client.sftp.lock().await;
                let sftp = guard.as_ref().ok_or_else(unavailable)?;
                let attrs = sftp
                    .symlink_metadata(path.clone())
                    .await
                    .map_err(|_| unavailable())?;
                if !attrs.is_regular() || attrs.size.unwrap_or(u64::MAX) > 16384 {
                    return Err(denied());
                }
                let file = sftp.open(path).await.map_err(|_| unavailable())?;
                let mut text = String::new();
                file.take(16385)
                    .read_to_string(&mut text)
                    .await
                    .map_err(|_| unavailable())?;
                if text.len() > 16384 || text.contains('\0') {
                    return Err(denied());
                }
                drop(guard);
                if !session_is_current(&self.sftp, &id, &client).await {
                    return Err(denied());
                }
                Ok(
                    json!({"content":super::executor::EphemeralSecretFilter::new(0,vec![]).redact(&text)}),
                )
            }
            _ => Err(denied()),
        }
    }
}

async fn session_is_current<T>(sessions: &Sessions<T>, id: &str, original: &Arc<T>) -> bool {
    session(sessions, id)
        .await
        .is_ok_and(|current| Arc::ptr_eq(&current, original))
}

fn safe_object_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 1024
        && !key.contains(char::is_control)
        && !key.contains('\\')
        && !key.contains('?')
        && !key.contains('#')
        && !key.contains('%')
        && key
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn safe_leaf(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

#[test]
fn sftp_session_paths_are_single_visible_names() {
    for invalid in ["", "..", "../secret", ".env", "sub/file", "a\\b", "name\n"] {
        assert!(!safe_leaf(invalid))
    }
    assert!(safe_leaf("report-01.txt"));
}

#[test]
fn object_preview_target_rejects_ambiguous_path_and_url_components() {
    for bad in [
        "",
        "../secret",
        "dir/../secret",
        "/object",
        "a//b",
        "a?query",
        "a#fragment",
        "%2e%2e/object",
        "a%2Fb",
        "a\\b",
        "a\n",
    ] {
        assert!(!safe_object_key(bad), "{bad}");
    }
    assert!(safe_object_key("reports/2026/summary.txt"));
}
