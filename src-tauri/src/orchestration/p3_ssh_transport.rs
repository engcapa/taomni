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
use russh::keys::ssh_key::HashAlg;
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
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
    pub frozen: bool,
    pub freeze_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SshStartOutcome {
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

/// Real `russh` SSH client transport authenticating via pinned host keys & configured Ed25519/RSA key.
/// When no credential is configured for an `env_id`, refuses with `ToolUnavailable` (fail-closed!).
#[derive(Default)]
pub struct RusshRemoteTransport {
    env_keys: Mutex<HashMap<String, Arc<PrivateKey>>>,
    default_key: Mutex<Option<Arc<PrivateKey>>>,
    timeout: Duration,
}

impl RusshRemoteTransport {
    pub fn unconfigured() -> Self {
        Self {
            env_keys: Mutex::new(HashMap::new()),
            default_key: Mutex::new(None),
            timeout: Duration::from_secs(10),
        }
    }

    pub fn with_default_key(key: PrivateKey) -> Self {
        Self {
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

    fn key_for_env(&self, env_id: &str) -> Result<Arc<PrivateKey>, OrchestrationError> {
        if let Ok(guard) = self.env_keys.lock() {
            if let Some(k) = guard.get(env_id) {
                return Ok(k.clone());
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

    fn run_remote_command(
        &self,
        env: &SshEnvRecord,
        command: &str,
    ) -> Result<Result<(String, Value, Option<i32>), String>, OrchestrationError> {
        let key = self.key_for_env(&env.env_id)?;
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
        let cmd = format!(
            "taomni-remote-exec start --exec-id {remote_execution_id} --run-id {run_id} --task-id {task_id} --dispatch-id {dispatch_id} --epoch {lease_epoch} --expires-ms {expires_at_ms} --root {}",
            env.worktree_root
        );
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshStartOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, exit_code)) => {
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
        let sub = if request_stop { "stop" } else { "status" };
        let cmd = if remote_command_id.trim().is_empty() {
            format!("taomni-remote-exec {sub} --exec-id {remote_execution_id}")
        } else {
            format!(
                "taomni-remote-exec {sub} --exec-id {remote_execution_id} --cmd-id {remote_command_id}"
            )
        };
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshProbeOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, _)) => {
                if body["remoteExecutionId"].as_str() != Some(remote_execution_id) {
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.sshExecutionIdMismatch",
                    ));
                }
                let stopped = body["stopped"].as_bool().unwrap_or(false);
                let exit_code = body["exitCode"].as_i64().map(|v| v as i32);
                let evidence = body["evidence"]
                    .as_str()
                    .unwrap_or("trusted_russh_probe")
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
        let cmd = format!(
            "taomni-remote-exec renew --exec-id {remote_execution_id} --cmd-id {remote_command_id} --expires-ms {new_expires_at_ms}"
        );
        match self.run_remote_command(env, &cmd)? {
            Err(observed_fingerprint) => Ok(SshLeaseOutcome::HostFingerprintMismatch {
                observed_fingerprint,
            }),
            Ok((observed_fingerprint, body, exit_code)) => {
                if exit_code != Some(0)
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
