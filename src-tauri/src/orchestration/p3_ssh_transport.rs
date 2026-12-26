//! Trusted `russh` SSH remote execution transport for P3 TASK-24a (R4-06).
//!
//! Security guarantees:
//! - Host identity (`SHA256:...`) is ALWAYS extracted from the real SSH server key presented during
//!   the `russh::client::Handler::check_server_key` handshake — NEVER from caller request params!
//! - Any host key mismatch aborts the handshake immediately and returns `HostFingerprintMismatch`
//!   so Core permanently commits `frozen = 1` before rejecting.
//! - Unconfigured transport fails closed with `ToolUnavailable` (`orch.error.sshTransportNotConfigured`)
//!   and NEVER synthesizes `running`/`live` or `verified_stopped`.

use super::contract::{ErrorCode, OrchestrationError};
use super::p3_ssh_env::{DEFAULT_REMOTE_EXECUTOR_PATH, REMOTE_EXECUTOR_CONTRACT_V1};
use russh::keys::ssh_key::HashAlg;
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate, decode_secret_key};
use russh::{ChannelMsg, client};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct SshEnvRecord {
    pub env_id: String,
    pub host: String,
    pub port: u16,
    pub restricted_account: String,
    pub host_fingerprint: String,
    pub worktree_root: String,
    pub credential_vault_ref: Option<String>,
    pub remote_executor_path: String,
    pub remote_executor_contract: String,
    pub frozen: bool,
    pub freeze_reason: Option<String>,
}

fn posix_shell_quote(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "'\\''"))
}

fn executor_bin(env: &SshEnvRecord) -> Result<String, OrchestrationError> {
    if !env.remote_executor_contract.is_empty()
        && env.remote_executor_contract != REMOTE_EXECUTOR_CONTRACT_V1
    {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.sshRemoteExecutorContractUnsupported",
        ));
    }
    let bin = if env.remote_executor_path.trim().is_empty() {
        DEFAULT_REMOTE_EXECUTOR_PATH
    } else {
        env.remote_executor_path.trim()
    };
    Ok(posix_shell_quote(bin))
}

#[derive(Debug, Clone)]
pub enum SshStartOutcome {
    NotSent(OrchestrationError),
    HostFingerprintMismatch {
        observed_fingerprint: String,
    },
    Started {
        observed_fingerprint: String,
        remote_command_id: String,
    },
}

#[derive(Debug, Clone)]
pub enum SshProbeOutcome {
    HostFingerprintMismatch {
        observed_fingerprint: String,
    },
    Status {
        observed_fingerprint: String,
        remote_execution_id: String,
        stopped: bool,
        exit_code: Option<i32>,
        evidence: String,
    },
}

#[derive(Debug, Clone)]
pub enum SshLeaseOutcome {
    HostFingerprintMismatch {
        observed_fingerprint: String,
    },
    Renewed {
        observed_fingerprint: String,
        remote_execution_id: String,
        expires_at_ms: i64,
    },
}

pub trait SshRemoteTransport: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn start_execution(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        lease_epoch: i64,
        expires_at_ms: i64,
    ) -> Result<SshStartOutcome, OrchestrationError>;

    fn probe_or_stop_execution(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        remote_command_id: &str,
        request_stop: bool,
    ) -> Result<SshProbeOutcome, OrchestrationError>;

    fn renew_lease(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        remote_command_id: &str,
        new_expires_at_ms: i64,
    ) -> Result<SshLeaseOutcome, OrchestrationError>;
}

/// Real `russh` SSH client transport authenticating via pinned host keys & Vault-resolved
/// (or explicitly registered) Ed25519/RSA private key (R4-06, R5-08).
/// When no credential is configured for an `env_id`, refuses with `ToolUnavailable` (fail-closed!).
#[derive(Default)]
pub struct RusshRemoteTransport {
    vault: Option<Arc<crate::vault::Vault>>,
    env_keys: Mutex<HashMap<String, Arc<PrivateKey>>>,
    default_key: Mutex<Option<Arc<PrivateKey>>>,
    timeout: Duration,
}

impl RusshRemoteTransport {
    pub fn unconfigured() -> Self {
        Self {
            vault: None,
            env_keys: Mutex::new(HashMap::new()),
            default_key: Mutex::new(None),
            timeout: Duration::from_secs(10),
        }
    }

    /// Production transport backed by the Core `Vault` (`vault:<id>` references resolved per call;
    /// zero plaintext private keys cached on disk or in orchestration SQLite) (R5-08).
    pub fn with_vault(vault: Arc<crate::vault::Vault>) -> Self {
        Self {
            vault: Some(vault),
            env_keys: Mutex::new(HashMap::new()),
            default_key: Mutex::new(None),
            timeout: Duration::from_secs(10),
        }
    }

    pub fn with_default_key(key: PrivateKey) -> Self {
        Self {
            vault: None,
            env_keys: Mutex::new(HashMap::new()),
            default_key: Mutex::new(Some(Arc::new(key))),
            timeout: Duration::from_secs(10),
        }
    }

    pub fn set_env_key(&self, env_id: impl Into<String>, key: PrivateKey) {
        if let Ok(mut guard) = self.env_keys.lock() {
            guard.insert(env_id.into(), Arc::new(key));
        }
    }

    fn key_for_env(&self, env: &SshEnvRecord) -> Result<Arc<PrivateKey>, OrchestrationError> {
        if let Ok(guard) = self.env_keys.lock() {
            if let Some(k) = guard.get(&env.env_id) {
                return Ok(k.clone());
            }
        }
        if let Some(ref vault_ref) = env.credential_vault_ref {
            let trimmed = vault_ref.trim();
            if !trimmed.is_empty() {
                let vault = self.vault.as_ref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.sshVaultNotWired",
                    )
                })?;
                let secret = match vault.resolve(trimmed) {
                    Ok(Some(s)) => s,
                    Ok(None) => {
                        return Err(OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.sshCredentialMustUseVaultRef",
                        ));
                    }
                    Err(err)
                        if err == crate::vault::ERR_VAULT_LOCKED
                            || err.contains("VAULT_LOCKED") =>
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::VaultLocked,
                            true,
                            "orch.error.vaultLocked",
                        ));
                    }
                    Err(err) if err == crate::vault::ERR_VAULT_NOT_FOUND => {
                        return Err(OrchestrationError::new(
                            ErrorCode::NotFound,
                            false,
                            "orch.error.sshVaultCredentialNotFound",
                        ));
                    }
                    Err(_) => {
                        return Err(OrchestrationError::new(
                            ErrorCode::ToolUnavailable,
                            false,
                            "orch.error.sshVaultResolveFailed",
                        ));
                    }
                };
                let parsed = decode_secret_key(secret.as_str(), None).map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.sshPrivateKeyInvalid",
                    )
                })?;
                return Ok(Arc::new(parsed));
            }
        }
        if let Ok(guard) = self.default_key.lock() {
            if let Some(k) = guard.as_ref() {
                return Ok(k.clone());
            }
        }
        Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.sshTransportNotConfigured",
        ))
    }

    fn probe_remote_executor(
        &self,
        env: &SshEnvRecord,
        bin: &str,
    ) -> Result<Option<String>, OrchestrationError> {
        let cmd = format!(
            "{bin} probe --contract {}",
            posix_shell_quote(REMOTE_EXECUTOR_CONTRACT_V1)
        );
        match self.run_remote_command(env, &cmd)? {
            Err(fingerprint) => Ok(Some(fingerprint)),
            Ok((_, body, Some(0)))
                if body["ready"] == true && body["contract"] == REMOTE_EXECUTOR_CONTRACT_V1 =>
            {
                Ok(None)
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.sshRemoteExecutorContractMismatch",
            )),
        }
    }

    fn run_remote_command(
        &self,
        env: &SshEnvRecord,
        command: &str,
    ) -> Result<Result<(String, Value, Option<i32>), String>, OrchestrationError> {
        let key = self.key_for_env(env)?;
        let env_clone = env.clone();
        let cmd_owned = command.to_string();
        let timeout = self.timeout;
        // Run async russh I/O on a dedicated single-thread runtime so sync `OrchestrationService::execute`
        // can safely invoke it both from sync tests and inside an existing Tokio runtime!
        let handle = std::thread::Builder::new()
            .name("p3-russh-exec".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.sshRuntimeFailed",
                        )
                    })?;
                rt.block_on(russh_exec_async(env_clone, key, cmd_owned, timeout))
            })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.sshRuntimeFailed",
                )
            })?;
        handle.join().map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.sshRuntimeFailed",
            )
        })?
    }
}

struct PinnedHostHandler {
    expected_fp: String,
    observed_fp: Arc<Mutex<Option<String>>>,
}

impl client::Handler for PinnedHostHandler {
    type Error = russh::Error;

    fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> impl std::future::Future<Output = Result<bool, Self::Error>> + Send {
        let fp = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                key.fingerprint(HashAlg::Sha256).to_string()
            }
            PublicKeyOrCertificate::Certificate(cert) => {
                cert.public_key().fingerprint(HashAlg::Sha256).to_string()
            }
        };
        let matched = fp == self.expected_fp;
        if let Ok(mut guard) = self.observed_fp.lock() {
            *guard = Some(fp);
        }
        async move { Ok(matched) }
    }
}

async fn russh_exec_async(
    env: SshEnvRecord,
    key: Arc<PrivateKey>,
    command: String,
    timeout: Duration,
) -> Result<Result<(String, Value, Option<i32>), String>, OrchestrationError> {
    let observed_fp = Arc::new(Mutex::new(None));
    let handler = PinnedHostHandler {
        expected_fp: env.host_fingerprint.clone(),
        observed_fp: observed_fp.clone(),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(timeout),
        ..Default::default()
    });
    let connect_res = tokio::time::timeout(
        timeout,
        client::connect(config, (env.host.as_str(), env.port), handler),
    )
    .await;

    let mut session = match connect_res {
        Ok(Ok(s)) => s,
        Ok(Err(err)) => {
            if let Some(obs) = observed_fp.lock().ok().and_then(|g| g.clone()) {
                if obs != env.host_fingerprint {
                    return Ok(Err(obs));
                }
            }
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                true,
                "orch.error.sshConnectFailed",
            )
            .with_details(json!({ "reason": err.to_string() })));
        }
        Err(_) => {
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                true,
                "orch.error.sshConnectTimeout",
            ));
        }
    };

    let verified_fp = observed_fp
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshHostKeyUnverified",
            )
        })?;
    if verified_fp != env.host_fingerprint {
        return Ok(Err(verified_fp));
    }

    let auth = session
        .authenticate_publickey(
            &env.restricted_account,
            PrivateKeyWithHashAlg::new(key, None),
        )
        .await
        .map_err(|e| {
            OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.sshAuthFailed")
                .with_details(json!({ "reason": e.to_string() }))
        })?;
    if !auth.success() {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.sshAuthFailed",
        ));
    }

    let mut channel = session.channel_open_session().await.map_err(|_| {
        OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            true,
            "orch.error.sshChannelOpenFailed",
        )
    })?;
    channel.exec(true, command.as_bytes()).await.map_err(|_| {
        OrchestrationError::new(ErrorCode::EffectUnknown, false, "orch.error.sshExecFailed")
    })?;

    let mut stdout = Vec::new();
    let mut exit_code: Option<i32> = None;
    let read_res = tokio::time::timeout(timeout, async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status as i32),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
    })
    .await;
    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "done", "en")
        .await;
    if read_res.is_err() {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.sshExecTimeout",
        ));
    }

    let parsed: Value = serde_json::from_slice(&stdout).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.sshInvalidRemoteResponse",
        )
    })?;
    Ok(Ok((verified_fp, parsed, exit_code)))
}

impl SshRemoteTransport for RusshRemoteTransport {
    fn start_execution(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        lease_epoch: i64,
        expires_at_ms: i64,
    ) -> Result<SshStartOutcome, OrchestrationError> {
        let bin = match executor_bin(env) {
            Ok(bin) => bin,
            Err(err) => return Ok(SshStartOutcome::NotSent(err)),
        };
        match self.probe_remote_executor(env, &bin) {
            Err(err) => return Ok(SshStartOutcome::NotSent(err)),
            Ok(Some(observed_fingerprint)) => {
                return Ok(SshStartOutcome::HostFingerprintMismatch {
                    observed_fingerprint,
                });
            }
            Ok(None) => {}
        }
        let cmd = format!(
            "{bin} start --exec-id {} --run-id {} --task-id {} --dispatch-id {} --epoch {lease_epoch} --expires-ms {expires_at_ms} --root {}",
            posix_shell_quote(remote_execution_id),
            posix_shell_quote(run_id),
            posix_shell_quote(task_id),
            posix_shell_quote(dispatch_id),
            posix_shell_quote(&env.worktree_root),
        );
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshStartOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, exit_code)) => {
                if body["contract"] != REMOTE_EXECUTOR_CONTRACT_V1 {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshRemoteExecutorContractMismatch",
                    ));
                }
                if exit_code != Some(0) || body["started"].as_bool() != Some(true) {
                    return Err(OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.sshRemoteStartRejected",
                    ));
                }
                if body["remoteExecutionId"].as_str() != Some(remote_execution_id) {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshExecutionIdMismatch",
                    ));
                }
                let remote_command_id = body["remoteCommandId"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::EffectUnknown,
                            false,
                            "orch.error.sshInvalidRemoteResponse",
                        )
                    })?
                    .to_string();
                Ok(SshStartOutcome::Started {
                    observed_fingerprint,
                    remote_command_id,
                })
            }
        }
    }

    fn probe_or_stop_execution(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        remote_command_id: &str,
        request_stop: bool,
    ) -> Result<SshProbeOutcome, OrchestrationError> {
        let bin = executor_bin(env)?;
        let sub = if request_stop { "stop" } else { "status" };
        let cmd = if remote_command_id.trim().is_empty() {
            format!(
                "{bin} {sub} --exec-id {}",
                posix_shell_quote(remote_execution_id)
            )
        } else {
            format!(
                "{bin} {sub} --exec-id {} --cmd-id {}",
                posix_shell_quote(remote_execution_id),
                posix_shell_quote(remote_command_id)
            )
        };
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshProbeOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, status)) => {
                if status != Some(0)
                    || body["contract"] != REMOTE_EXECUTOR_CONTRACT_V1
                    || (!remote_command_id.is_empty()
                        && body["remoteCommandId"] != remote_command_id)
                    || !body["stopped"].is_boolean()
                    || body["remoteExecutionId"].as_str() != Some(remote_execution_id)
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshExecutionIdMismatch",
                    ));
                }
                let stopped = body["stopped"].as_bool().unwrap_or(false);
                let exit_code = body["exitCode"]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok());
                if stopped && exit_code.is_none() {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshInvalidRemoteResponse",
                    ));
                }
                let evidence = body["evidence"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::EffectUnknown,
                            false,
                            "orch.error.sshInvalidRemoteResponse",
                        )
                    })?
                    .to_string();
                Ok(SshProbeOutcome::Status {
                    observed_fingerprint,
                    remote_execution_id: remote_execution_id.to_string(),
                    stopped,
                    exit_code,
                    evidence,
                })
            }
        }
    }

    fn renew_lease(
        &self,
        env: &SshEnvRecord,
        remote_execution_id: &str,
        remote_command_id: &str,
        new_expires_at_ms: i64,
    ) -> Result<SshLeaseOutcome, OrchestrationError> {
        let bin = executor_bin(env)?;
        let cmd = format!(
            "{bin} renew --exec-id {} --cmd-id {} --expires-ms {new_expires_at_ms}",
            posix_shell_quote(remote_execution_id),
            posix_shell_quote(remote_command_id),
        );
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshLeaseOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, exit_code)) => {
                if exit_code != Some(0)
                    || body["contract"] != REMOTE_EXECUTOR_CONTRACT_V1
                    || body["remoteCommandId"] != remote_command_id
                    || body["expiresAtMs"] != new_expires_at_ms
                    || body["renewed"].as_bool() != Some(true)
                    || body["remoteExecutionId"].as_str() != Some(remote_execution_id)
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshLeaseRenewFailed",
                    ));
                }
                Ok(SshLeaseOutcome::Renewed {
                    observed_fingerprint,
                    remote_execution_id: remote_execution_id.to_string(),
                    expires_at_ms: new_expires_at_ms,
                })
            }
        }
    }
}
