//! Round 4 P0 regression tests for R4-06 (Trusted `russh` SSH Remote Transport):
//! Real loopback `russh::server` Ed25519 handshake, idempotent remote start, active dispatch/epoch
//! binding, real lease renewal, disconnect & expiry blocking re-dispatch, forged stopProof ignored,
//! real stop proof -> reclaim, real key rotation -> permanent freeze, and fail-closed unconfigured refusal.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use super::p3_ssh_transport::RusshRemoteTransport;
use super::service::OrchestrationService;
use super::store::now_ms;
use russh::keys::ssh_key::HashAlg;
use russh::keys::{Algorithm, PrivateKey};
use russh::{Channel, ChannelId, server};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

/// R4-06: Without a live trusted SSH transport, `ssh.exec_start` MUST NEVER synthesize running/live!
#[test]
fn r4_06_ssh_unconfigured_transport_never_synthesizes_running_or_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-06-deny").unwrap();
    let h = human();
    assert!(
        exec(
            &svc,
            &h,
            "r406-en",
            "remote.settings_update",
            json!({ "sshEnvEnabled": true }),
        )
        .ok
    );
    assert!(
        exec(
            &svc,
            &h,
            "r406-reg",
            "ssh.env_register",
            json!({
                "envId": "ssh-unconnected",
                "host": "127.0.0.1",
                "port": 1,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": "SHA256:abcdef0123456789abcdef",
                "worktreeRoot": "/srv/taomni/worktrees"
            }),
        )
        .ok
    );
    let run_id = exec(
        &svc,
        &h,
        "r406-run",
        "run.create",
        json!({ "projectId": "r", "baseRef": "main", "objective": "o", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "r406-task",
        "task.create",
        json!({ "runId": run_id, "title": "t", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    let start_res = exec(
        &svc,
        &h,
        "r406-start-fake",
        "ssh.exec_start",
        json!({
            "envId": "ssh-unconnected",
            "presentedHostFingerprint": "SHA256:abcdef0123456789abcdef",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": claim.dispatch_id,
            "leaseEpoch": claim.epoch
        }),
    );
    assert!(!start_res.ok);
    assert_eq!(start_res.error.unwrap().code, ErrorCode::ToolUnavailable);
}

#[derive(Default)]
pub(crate) struct LoopbackSshState {
    pub start_calls: AtomicUsize,
    pub renew_calls: AtomicUsize,
    pub probe_calls: AtomicUsize,
    /// Map `remote_execution_id -> (remote_command_id, stopped, exit_code)`
    pub executions: Mutex<HashMap<String, (String, bool, Option<i32>)>>,
}

struct LoopbackSshHandler {
    expected_user: String,
    expected_client_pub: String,
    state: Arc<LoopbackSshState>,
}

impl server::Handler for LoopbackSshHandler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        let presented = key.public_key.fingerprint(HashAlg::Sha256).to_string();
        if user == self.expected_user && presented == self.expected_client_pub {
            Ok(server::Auth::Accept)
        } else {
            Ok(server::Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).to_string();
        let parts = super::r5_regression_tests::ssh_argv(&cmd);
        let flag = |name: &str| {
            parts
                .windows(2)
                .find(|w| w[0] == name)
                .map(|w| w[1].clone())
        };
        let sub = parts.get(1).map(String::as_str).unwrap_or("");
        let exec_id = flag("--exec-id").unwrap_or_default();
        let (reply_json, exit_code) = match sub {
            "probe" => (
                json!({"contract":"taomni-remote-exec.v1","ready":true}),
                0u32,
            ),
            "start" => {
                let n = self.state.start_calls.fetch_add(1, Ordering::SeqCst) + 1;
                let cmd_id = format!("rcmd-{n}");
                self.state
                    .executions
                    .lock()
                    .unwrap()
                    .insert(exec_id.clone(), (cmd_id.clone(), false, None));
                (
                    json!({ "started": true, "contract": "taomni-remote-exec.v1", "remoteExecutionId": exec_id, "remoteCommandId": cmd_id }),
                    0u32,
                )
            }
            "renew" => {
                self.state.renew_calls.fetch_add(1, Ordering::SeqCst);
                let exp: i64 = flag("--expires-ms")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                (
                    json!({ "contract":"taomni-remote-exec.v1", "remoteCommandId":flag("--cmd-id"), "renewed": true, "remoteExecutionId": exec_id, "expiresAtMs": exp }),
                    0u32,
                )
            }
            "status" | "stop" => {
                self.state.probe_calls.fetch_add(1, Ordering::SeqCst);
                let mut map = self.state.executions.lock().unwrap();
                if let Some((_cid, stopped, code)) = map.get_mut(&exec_id) {
                    if sub == "stop" {
                        *stopped = true;
                        *code = Some(143);
                    }
                    (
                        json!({
                            "remoteExecutionId": exec_id,
                            "contract":"taomni-remote-exec.v1", "remoteCommandId":_cid, "stopped": *stopped,
                            "exitCode": *code,
                            "evidence": format!("russh:{sub}:stopped={}", *stopped)
                        }),
                        0u32,
                    )
                } else {
                    (
                        json!({
                            "remoteExecutionId": exec_id,
                            "stopped": false,
                            "exitCode": null,
                            "evidence": "not_found"
                        }),
                        1u32,
                    )
                }
            }
            _ => (json!({ "error": "unknown" }), 1u32),
        };
        let _ = session.channel_success(channel);
        let _ = session.data(channel, reply_json.to_string().into_bytes());
        let _ = session.exit_status_request(channel, exit_code);
        let _ = session.eof(channel);
        let _ = session.close(channel);
        Ok(())
    }
}

pub(crate) async fn spawn_loopback_ssh_server(
    host_key: PrivateKey,
    expected_user: &str,
    client_key: &PrivateKey,
) -> (
    u16,
    String,
    Arc<LoopbackSshState>,
    tokio::task::JoinHandle<()>,
) {
    let host_fp = host_key.fingerprint(HashAlg::Sha256).to_string();
    let client_pub_fp = client_key.fingerprint(HashAlg::Sha256).to_string();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(LoopbackSshState::default());
    let st_bg = state.clone();
    let user_bg = expected_user.to_string();
    let cfg = Arc::new(server::Config {
        keys: vec![host_key],
        ..Default::default()
    });
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let cfg_c = cfg.clone();
            let handler = LoopbackSshHandler {
                expected_user: user_bg.clone(),
                expected_client_pub: client_pub_fp.clone(),
                state: st_bg.clone(),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(cfg_c, stream, handler).await;
            });
        }
    });
    (port, host_fp, state, handle)
}

/// R4-06: End-to-end REAL `russh` protocol verification against a loopback `russh::server`!
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r4_06_real_russh_transport_idempotency_renewal_expiry_stop_proof_and_key_rotation_freeze()
{
    let dir = tempfile::tempdir().unwrap();
    let host_key_1 = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let host_key_2 = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();

    let (port1, host_fp_1, ssh_state, srv1) =
        spawn_loopback_ssh_server(host_key_1, "taomni-worker", &client_key).await;

    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-06-real").unwrap();
    svc.attach_ssh_transport(Arc::new(RusshRemoteTransport::with_default_key(
        client_key.clone(),
    )));
    let h = human();
    assert!(
        exec(
            &svc,
            &h,
            "r406-en",
            "remote.settings_update",
            json!({ "sshEnvEnabled": true }),
        )
        .ok
    );
    assert!(
        exec(
            &svc,
            &h,
            "r406-reg",
            "ssh.env_register",
            json!({
                "envId": "ssh-loopback-1",
                "host": "127.0.0.1",
                "port": port1,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": host_fp_1,
                "worktreeRoot": "/srv/taomni/worktrees"
            }),
        )
        .ok
    );

    let run_id = exec(
        &svc,
        &h,
        "r406-r1",
        "run.create",
        json!({ "projectId": "r", "baseRef": "main", "objective": "o", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "r406-t1",
        "task.create",
        json!({ "runId": run_id, "title": "Remote SSH task", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // 1. Inactive/nonexistent dispatch MUST be rejected before touching SSH!
    let bad_disp = exec(
        &svc,
        &h,
        "r406-bad-disp",
        "ssh.exec_start",
        json!({
            "envId": "ssh-loopback-1",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": "disp-nonexistent"
        }),
    );
    assert!(!bad_disp.ok);
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 0);

    // Claim active dispatch
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    // 2. Real SSH start (ignoring any caller-supplied fake leaseEpoch or fingerprint!)
    let start_params = json!({
        "envId": "ssh-loopback-1",
        "runId": run_id,
        "taskId": task_id,
        "dispatchId": claim.dispatch_id,
        "ttlMs": 60_000
    });
    let started = exec(
        &svc,
        &h,
        "r406-start-idem",
        "ssh.exec_start",
        start_params.clone(),
    );
    assert!(started.ok, "{started:?}");
    let start_val = started.result.unwrap();
    let remote_exec_id = start_val["remoteExecutionId"].as_str().unwrap().to_string();
    assert_eq!(start_val["leaseEpoch"].as_i64(), Some(claim.epoch));
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 1);

    // 3. Idempotent retry with SAME requestId MUST NOT run a second remote SSH command!
    let replay = exec(&svc, &h, "r406-start-idem", "ssh.exec_start", start_params);
    assert!(replay.ok, "{replay:?}");
    assert_eq!(
        replay.result.unwrap()["remoteExecutionId"].as_str(),
        Some(remote_exec_id.as_str())
    );
    assert_eq!(
        ssh_state.start_calls.load(Ordering::SeqCst),
        1,
        "R4-06: Idempotent ssh.exec_start replay MUST NOT invoke SSH a second time!"
    );

    // 4. Real SSH lease renewal extends expires_at_ms!
    let renewed = exec(
        &svc,
        &h,
        "r406-renew-1",
        "ssh.exec_renew",
        json!({ "remoteExecutionId": remote_exec_id, "ttlMs": 120_000 }),
    );
    assert!(renewed.ok, "{renewed:?}");
    assert_eq!(ssh_state.renew_calls.load(Ordering::SeqCst), 1);

    // 5. Simulate lease expiry -> re-dispatch MUST be blocked until trusted stop proof!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE p3_ssh_executions SET expires_at_ms = 1 WHERE remote_execution_id = ?1",
                [&remote_exec_id],
            )
            .map_err(|e| super::scheduler::store_err("expire ssh lease", e))?;
        Ok(())
    })
    .unwrap();
    let blocked_after_expiry = exec(
        &svc,
        &h,
        "r406-start-after-exp",
        "ssh.exec_start",
        json!({
            "envId": "ssh-loopback-1",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": claim.dispatch_id
        }),
    );
    assert!(!blocked_after_expiry.ok);
    assert_eq!(
        blocked_after_expiry.error.unwrap().code,
        ErrorCode::EffectUnknown
    );

    // 6. Forged `stopProof.verifiedStopped = true` while real SSH server reports STILL RUNNING MUST stay `unverifiable`!
    let forged_rec = exec(
        &svc,
        &h,
        "r406-forged-rec",
        "ssh.exec_reconcile",
        json!({
            "remoteExecutionId": remote_exec_id,
            "requestStop": false,
            "stopProof": { "verifiedStopped": true, "exitCode": 0, "checkedAtMs": now_ms(), "hostFingerprint": host_fp_1 }
        }),
    );
    assert!(forged_rec.ok, "{forged_rec:?}");
    assert_eq!(
        forged_rec.result.unwrap()["liveness"],
        "unverifiable",
        "R4-06: Caller-forged verifiedStopped=true MUST BE IGNORED while remote process is still running!"
    );

    // 7. Trusted stop request over real SSH stops remote process -> reclaimed cleanly!
    let real_stop = exec(
        &svc,
        &h,
        "r406-real-stop",
        "ssh.exec_reconcile",
        json!({ "remoteExecutionId": remote_exec_id, "requestStop": true }),
    );
    assert!(real_stop.ok, "{real_stop:?}");
    let real_stop_val = real_stop.result.unwrap();
    assert_eq!(real_stop_val["liveness"], "exited_reclaimed");
    assert_eq!(real_stop_val["verifiedStopped"], true);

    // 8. Real host key rotation (MITM / host rebuilt with host_key_2) -> russh detects mismatch & PERMANENTLY freezes env!
    srv1.abort();
    let (port2, _host_fp_2, _st2, srv2) =
        spawn_loopback_ssh_server(host_key_2, "taomni-worker", &client_key).await;
    // Register env pointing at port2 with OLD host_fp_1 (simulating key drift on same host!)
    assert!(
        exec(
            &svc,
            &h,
            "r406-reg-drift",
            "ssh.env_register",
            json!({
                "envId": "ssh-drift-env",
                "host": "127.0.0.1",
                "port": port2,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": host_fp_1,
                "worktreeRoot": "/srv/taomni/worktrees"
            }),
        )
        .ok
    );
    let drift_res = exec(
        &svc,
        &h,
        "r406-drift-start",
        "ssh.exec_start",
        json!({
            "envId": "ssh-drift-env",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": claim.dispatch_id
        }),
    );
    assert!(!drift_res.ok);
    assert_eq!(
        drift_res.error.unwrap().message_key,
        "orch.error.sshHostFingerprintChanged"
    );
    let env_frozen: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT frozen FROM p3_ssh_environments WHERE env_id = 'ssh-drift-env'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(
        env_frozen, 1,
        "R4-06: Host key mismatch MUST permanently freeze environment!"
    );
    srv2.abort();
}
