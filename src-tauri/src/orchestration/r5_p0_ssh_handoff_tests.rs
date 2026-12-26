//! Round 5 P0 regression tests (R5-04 & R5-05):
//! - R5-04: SSH pre-persist idempotency, concurrent start blocking, lost-response retention, restart recovery, trusted stop proof.
//! - R5-05: Production lifecycle wiring of `bump_mailbox_generation` on consumer reconnect & takeover (zero manual bumps!).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use super::p3_ssh_transport::RusshRemoteTransport;
use super::service::OrchestrationService;
use super::store::now_ms;
use russh::keys::ssh_key::HashAlg;
use russh::keys::{Algorithm, PrivateKey};
use russh::{Channel, ChannelId, server};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn bound_worker(run_id: &str, dispatch_id: &str, epoch: u64) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("worker:{dispatch_id}"),
        role: PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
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

fn create_task(
    svc: &OrchestrationService,
    h: &AuthenticatedPrincipal,
    req_id: &str,
    run_id: &str,
    title: &str,
    agent_id: &str,
) -> String {
    exec(
        svc,
        h,
        req_id,
        "task.create",
        json!({ "runId": run_id, "title": title, "agentId": agent_id }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string()
}

fn confirm_handoff(
    svc: &OrchestrationService,
    h: &AuthenticatedPrincipal,
    tag: &str,
    run_id: &str,
    src_tid: &str,
    dst_tid: &str,
) -> (String, String) {
    let prep = exec(
        svc,
        h,
        &format!("p-{tag}"),
        "handoff.prepare",
        json!({
            "sourceTaskId": src_tid,
            "sourceRevision": 1,
            "targetThread": dst_tid,
            "budgetBytes": 4096,
            "items": [{ "itemId": format!("ctx-{tag}"), "kind": "summary", "label": "internal", "content": format!("{tag} ctx"), "priority": 10 }]
        }),
    )
    .result
    .unwrap();
    let hid = prep["handoffId"].as_str().unwrap().to_string();
    let ph = prep["previewHash"].as_str().unwrap().to_string();
    let del = exec(
        svc,
        h,
        &format!("c-{tag}"),
        "handoff.confirm",
        json!({ "handoffId": hid, "targetThread": dst_tid, "previewHash": ph, "runId": run_id, "deliveryMode": "native" }),
    )
    .result
    .unwrap()["deliveryId"]
        .as_str()
        .unwrap()
        .to_string();
    (hid, del)
}

#[derive(Default)]
struct FaultySshState {
    start_calls: AtomicUsize,
    start_delay_ms: AtomicU64,
    drop_start_reply: AtomicBool,
    executions: Mutex<HashMap<String, (String, bool, Option<i32>)>>,
}

struct FaultySshHandler {
    expected_user: String,
    expected_client_pub: String,
    state: Arc<FaultySshState>,
}

impl server::Handler for FaultySshHandler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        let fp = key.public_key.fingerprint(HashAlg::Sha256).to_string();
        if user == self.expected_user && fp == self.expected_client_pub {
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
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        let flag = |name: &str| -> Option<String> {
            parts
                .windows(2)
                .find(|w| w[0] == name)
                .map(|w| w[1].to_string())
        };
        let sub = parts.get(1).copied().unwrap_or("");
        let exec_id = flag("--exec-id").unwrap_or_default();
        if sub == "start" {
            let delay = self.state.start_delay_ms.load(Ordering::SeqCst);
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            let n = self.state.start_calls.fetch_add(1, Ordering::SeqCst) + 1;
            let cmd_id = format!("rcmd-r504-{n}");
            self.state
                .executions
                .lock()
                .unwrap()
                .insert(exec_id.clone(), (cmd_id.clone(), false, None));
            if self.state.drop_start_reply.load(Ordering::SeqCst) {
                let _ = session.channel_success(channel);
                let _ = session.eof(channel);
                let _ = session.close(channel);
                return Ok(());
            }
            let reply = json!({
                "started": true,
                "remoteExecutionId": exec_id,
                "remoteCommandId": cmd_id
            });
            let _ = session.channel_success(channel);
            let _ = session.data(channel, reply.to_string().into_bytes());
            let _ = session.exit_status_request(channel, 0);
            let _ = session.eof(channel);
            let _ = session.close(channel);
            return Ok(());
        }
        let (reply, code) = match sub {
            "status" | "stop" => {
                let mut map = self.state.executions.lock().unwrap();
                if let Some((_cid, stopped, ec)) = map.get_mut(&exec_id) {
                    if sub == "stop" {
                        *stopped = true;
                        *ec = Some(143);
                    }
                    (
                        json!({
                            "remoteExecutionId": exec_id,
                            "stopped": *stopped,
                            "exitCode": *ec,
                            "evidence": format!("r504:{sub}:stopped={}", *stopped)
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
        let _ = session.data(channel, reply.to_string().into_bytes());
        let _ = session.exit_status_request(channel, code);
        let _ = session.eof(channel);
        let _ = session.close(channel);
        Ok(())
    }
}

async fn spawn_faulty_ssh_server(
    host_key: PrivateKey,
    user: &str,
    client_key: &PrivateKey,
) -> (
    u16,
    String,
    Arc<FaultySshState>,
    tokio::task::JoinHandle<()>,
) {
    let host_fp = host_key.fingerprint(HashAlg::Sha256).to_string();
    let client_pub = client_key.fingerprint(HashAlg::Sha256).to_string();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(FaultySshState::default());
    let cfg = Arc::new(server::Config {
        keys: vec![host_key],
        ..Default::default()
    });
    let st_bg = state.clone();
    let user_bg = user.to_string();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let c = cfg.clone();
            let h = FaultySshHandler {
                expected_user: user_bg.clone(),
                expected_client_pub: client_pub.clone(),
                state: st_bg.clone(),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(c, stream, h).await;
            });
        }
    });
    (port, host_fp, state, handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r5_04_ssh_pre_persist_blocks_concurrent_start_retains_lost_response_and_recovers_on_restart()
 {
    let dir = tempfile::tempdir().unwrap();
    let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let (port, host_fp, ssh_state, srv) =
        spawn_faulty_ssh_server(host_key, "taomni-worker", &client_key).await;

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r5-04").unwrap());
    svc.attach_ssh_transport(Arc::new(RusshRemoteTransport::with_default_key(
        client_key.clone(),
    )));
    let h = human();
    assert!(
        exec(
            &svc,
            &h,
            "r504-en",
            "remote.settings_update",
            json!({ "sshEnvEnabled": true })
        )
        .ok
    );
    assert!(
        exec(
            &svc,
            &h,
            "r504-reg",
            "ssh.env_register",
            json!({
                "envId": "ssh-r504",
                "host": "127.0.0.1",
                "port": port,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": host_fp,
                "worktreeRoot": "/srv/taomni/wt"
            })
        )
        .ok
    );
    let _ = exec(
        &svc,
        &h,
        "r504-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 6 }),
    );
    let run_id = exec(
        &svc,
        &h,
        "r504-run",
        "run.create",
        json!({ "projectId": "r", "baseRef": "main", "objective": "R5-04", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    // 1. Concurrent duplicate start on the SAME task MUST only launch ONCE!
    let t1 = exec(
        &svc,
        &h,
        "r504-t1",
        "task.create",
        json!({ "runId": run_id, "title": "Concurrent SSH task", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&c1.dispatch_id, now_ms()))
        .unwrap();

    ssh_state.start_delay_ms.store(180, Ordering::SeqCst);
    let svc_a = svc.clone();
    let svc_b = svc.clone();
    let p_a =
        json!({ "envId": "ssh-r504", "runId": run_id, "taskId": t1, "dispatchId": c1.dispatch_id });
    let p_b = p_a.clone();
    let h_a = human();
    let h_b = human();
    let j1 = tokio::task::spawn_blocking(move || {
        exec(&svc_a, &h_a, "r504-conc-1", "ssh.exec_start", p_a)
    });
    let j2 = tokio::task::spawn_blocking(move || {
        exec(&svc_b, &h_b, "r504-conc-2", "ssh.exec_start", p_b)
    });
    let (r1, r2) = (j1.await.unwrap(), j2.await.unwrap());
    assert_eq!(
        usize::from(r1.ok) + usize::from(r2.ok),
        1,
        "R5-04: Exactly ONE concurrent ssh.exec_start may succeed! r1={r1:?} r2={r2:?}"
    );
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 1);

    let dup_live = exec(
        &svc,
        &h,
        "r504-dup-live",
        "ssh.exec_start",
        json!({ "envId": "ssh-r504", "runId": run_id, "taskId": t1, "dispatchId": c1.dispatch_id }),
    );
    assert!(!dup_live.ok);
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 1);

    // 2. Lost response after remote exec started MUST retain record & forbid blind retry!
    ssh_state.start_delay_ms.store(0, Ordering::SeqCst);
    ssh_state.drop_start_reply.store(true, Ordering::SeqCst);
    let t2 = exec(
        &svc,
        &h,
        "r504-t2",
        "task.create",
        json!({ "runId": run_id, "title": "Lost response SSH task", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&c2.dispatch_id, now_ms()))
        .unwrap();

    let lost_params =
        json!({ "envId": "ssh-r504", "runId": run_id, "taskId": t2, "dispatchId": c2.dispatch_id });
    let lost_res = exec(
        &svc,
        &h,
        "r504-lost-1",
        "ssh.exec_start",
        lost_params.clone(),
    );
    assert!(!lost_res.ok);
    assert_eq!(
        lost_res.error.as_ref().unwrap().code,
        ErrorCode::EffectUnknown
    );
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 2);

    let (lost_exec_id, lost_liveness): (String, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT remote_execution_id, liveness FROM p3_ssh_executions WHERE task_id = ?1",
                    [&t2],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .expect("R5-04: Lost response MUST leave durable p3_ssh_executions record!");
    assert_eq!(lost_liveness, "unverifiable");

    let retry_same = exec(
        &svc,
        &h,
        "r504-lost-1",
        "ssh.exec_start",
        lost_params.clone(),
    );
    let retry_new = exec(&svc, &h, "r504-lost-2", "ssh.exec_start", lost_params);
    assert!(!retry_same.ok && retry_same.error.unwrap().code == ErrorCode::EffectUnknown);
    assert!(!retry_new.ok && retry_new.error.unwrap().code == ErrorCode::EffectUnknown);
    assert_eq!(ssh_state.start_calls.load(Ordering::SeqCst), 2);

    let rec_live = exec(
        &svc,
        &h,
        "r504-rec-live",
        "ssh.exec_reconcile",
        json!({ "remoteExecutionId": lost_exec_id, "requestStop": false }),
    );
    assert!(rec_live.ok, "{rec_live:?}");
    assert_eq!(rec_live.result.unwrap()["liveness"], "unverifiable");
    let rec_stop = exec(
        &svc,
        &h,
        "r504-rec-stop",
        "ssh.exec_reconcile",
        json!({ "remoteExecutionId": lost_exec_id, "requestStop": true }),
    );
    assert!(rec_stop.ok, "{rec_stop:?}");
    assert_eq!(rec_stop.result.unwrap()["liveness"], "exited_reclaimed");

    // 3. Process restart MUST mark live `running` SSH execution `unverifiable`!
    drop(svc);
    let svc2 = OrchestrationService::open_persistent(dir.path(), "gen-r5-04-restart").unwrap();
    svc2.attach_ssh_transport(Arc::new(RusshRemoteTransport::with_default_key(client_key)));
    let t1_liveness: String = svc2
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT liveness FROM p3_ssh_executions WHERE task_id = ?1",
                    [&t1],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(
        t1_liveness, "unverifiable",
        "R5-04: Restart recovery MUST transition orphaned running SSH execution to unverifiable!"
    );
    srv.abort();
}

#[test]
fn r5_05_handoff_consumer_generation_wired_into_takeover_and_reconnect_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r5-05").unwrap();
    let h = human();
    let _ = exec(
        &svc,
        &h,
        "r505-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 6 }),
    );

    let run_id = exec(
        &svc,
        &h,
        "r505-run",
        "run.create",
        json!({ "projectId": "repo-r505", "baseRef": "main", "objective": "Handoff lifecycle", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let src_tid = create_task(&svc, &h, "r505-src", &run_id, "Source", "Claude Code");
    let dst_reconnect = create_task(
        &svc,
        &h,
        "r505-dst1",
        &run_id,
        "Reconnect recipient",
        "Codex",
    );
    let dst_takeover = create_task(
        &svc,
        &h,
        "r505-dst2",
        &run_id,
        "Takeover recipient",
        "Codex",
    );

    let mut claims = Vec::new();
    while let Some(c) = svc.commit(|s| s.claim_next(now_ms())).unwrap() {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
        claims.push(c);
    }
    let c_rec = claims
        .iter()
        .find(|c| c.task_id == dst_reconnect)
        .unwrap()
        .clone();
    let c_take = claims
        .iter()
        .find(|c| c.task_id == dst_takeover)
        .unwrap()
        .clone();

    // Part A: Reconnect lifecycle (`question.ask` -> `on_provider_idle` -> `question.answer` -> `claim_next` resume)
    let (hid1, del1) = confirm_handoff(&svc, &h, "r505-1", &run_id, &src_tid, &dst_reconnect);

    let w_rec_e1 = bound_worker(&run_id, &c_rec.dispatch_id, c_rec.epoch as u64);
    let chk1 = exec(
        &svc,
        &w_rec_e1,
        "r505-chk1",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    assert_eq!(chk1["deliveries"][0]["consumerGeneration"], 1);
    assert_eq!(chk1["deliveries"][0]["redelivered"], false);

    let qid = exec(
        &svc,
        &w_rec_e1,
        "r505-q1",
        "question.ask",
        json!({ "dispatchId": c_rec.dispatch_id, "body": "Wait for human", "allowedResponders": ["human"] }),
    )
    .result
    .unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();
    svc.commit(|s| s.on_provider_idle(&c_rec.dispatch_id, now_ms()))
        .unwrap();
    assert!(
        exec(
            &svc,
            &h,
            "r505-ans1",
            "question.answer",
            json!({ "questionId": qid, "dispatchId": c_rec.dispatch_id, "revision": "1", "body": "Proceed" }),
        )
        .ok
    );
    let resumed = svc
        .commit(|s| s.claim_next(now_ms()))
        .unwrap()
        .expect("resumed dispatch must be claimed");
    assert!(resumed.resumed);

    // Old consumer principal (stale epoch 1) MUST be rejected!
    assert!(
        !exec(
            &svc,
            &w_rec_e1,
            "r505-stale-principal-mack",
            "mail.ack",
            json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": 1 }),
        )
        .ok
    );

    // Even the active reconnected principal (epoch 2) attempting old consumerGeneration=1
    // MUST be rejected with StaleRevision because production `claim_next` bumped mailbox generation!
    let w_rec_e2 = bound_worker(&run_id, &resumed.dispatch_id, resumed.epoch as u64);
    let stale_mail_ack = exec(
        &svc,
        &w_rec_e2,
        "r505-stale-mack",
        "mail.ack",
        json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": 1 }),
    );
    assert!(!stale_mail_ack.ok && stale_mail_ack.error.unwrap().code == ErrorCode::StaleRevision);

    // Reconnected consumer checks mail WITHOUT manual lease reset -> gets gen>=2, redelivered=true!
    let chk2 = exec(
        &svc,
        &w_rec_e2,
        "r505-chk2",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    let dels2 = chk2["deliveries"].as_array().unwrap();
    assert_eq!(dels2.len(), 1);
    let new_gen = dels2[0]["consumerGeneration"].as_u64().unwrap();
    assert!(new_gen >= 2);
    assert_eq!(dels2[0]["redelivered"], true);

    assert!(
        exec(
            &svc,
            &w_rec_e2,
            "r505-mack2",
            "mail.ack",
            json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": new_gen }),
        )
        .ok
    );
    let hack1 = exec(
        &svc,
        &w_rec_e2,
        "r505-hack1",
        "handoff.ack",
        json!({ "handoffId": hid1, "recipientThread": dst_reconnect, "deliveryId": del1, "consumerGeneration": new_gen }),
    );
    assert!(hack1.ok, "{hack1:?}");
    assert_eq!(hack1.result.unwrap()["deliveryState"], "injected");
    let empty_chk = exec(
        &svc,
        &w_rec_e2,
        "r505-chk3",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    assert_eq!(empty_chk["deliveries"].as_array().unwrap().len(), 0);
    let total_rec_dels: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM deliveries WHERE mailbox_id = ?1",
                    [&dst_reconnect],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(total_rec_dels, 1);

    // Part B: Takeover lifecycle (attempt 1 fails -> worker.retry -> attempt 2 takes over & bumps gen;
    // AND worker.abandon immediately bumps mailbox generation!)
    let (hid2, del2) = confirm_handoff(&svc, &h, "r505-2", &run_id, &src_tid, &dst_takeover);

    let w_take_1 = bound_worker(&run_id, &c_take.dispatch_id, c_take.epoch as u64);
    let tc1 = exec(
        &svc,
        &w_take_1,
        "r505-tchk1",
        "mail.check",
        json!({ "mailboxId": dst_takeover }),
    )
    .result
    .unwrap();
    assert_eq!(tc1["deliveries"][0]["consumerGeneration"], 1);

    let rev_take: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id = ?1",
                    [&dst_takeover],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(
        exec(
            &svc,
            &w_take_1,
            "r505-take1-fail",
            "worker.done",
            json!({ "taskId": dst_takeover, "dispatchId": c_take.dispatch_id, "revision": rev_take.to_string(), "outcome": "failed", "evidenceRefs": ["fail1"] }),
        )
        .ok
    );
    svc.commit(|s| s.confirm_stop(&c_take.dispatch_id, now_ms()))
        .unwrap();
    assert!(
        exec(
            &svc,
            &h,
            "r505-retry-take",
            "worker.retry",
            json!({ "taskId": dst_takeover })
        )
        .ok
    );
    let c_take_2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(c_take_2.attempt_seq, 2);
    svc.commit(|s| s.mark_dispatch_active(&c_take_2.dispatch_id, now_ms()))
        .unwrap();
    let w_take_2 = bound_worker(&run_id, &c_take_2.dispatch_id, c_take_2.epoch as u64);

    let stale_take_ack = exec(
        &svc,
        &w_take_2,
        "r505-stale-take",
        "mail.ack",
        json!({ "mailboxId": dst_takeover, "deliveryId": del2, "consumerGeneration": 1 }),
    );
    assert!(!stale_take_ack.ok && stale_take_ack.error.unwrap().code == ErrorCode::StaleRevision);

    let tc2 = exec(
        &svc,
        &w_take_2,
        "r505-tchk2",
        "mail.check",
        json!({ "mailboxId": dst_takeover }),
    )
    .result
    .unwrap();
    let take_gen = tc2["deliveries"][0]["consumerGeneration"].as_u64().unwrap();
    assert!(take_gen >= 2 && tc2["deliveries"][0]["redelivered"] == true);
    assert!(
        exec(
            &svc,
            &w_take_2,
            "r505-tmack2",
            "mail.ack",
            json!({ "mailboxId": dst_takeover, "deliveryId": del2, "consumerGeneration": take_gen }),
        )
        .ok
    );
    let hack2 = exec(
        &svc,
        &w_take_2,
        "r505-thack2",
        "handoff.ack",
        json!({ "handoffId": hid2, "recipientThread": dst_takeover, "deliveryId": del2, "consumerGeneration": take_gen }),
    );
    assert!(hack2.ok && hack2.result.unwrap()["deliveryState"] == "injected");

    assert!(
        exec(
            &svc,
            &h,
            "r505-abandon-2",
            "worker.abandon",
            json!({ "dispatchId": c_take_2.dispatch_id })
        )
        .ok
    );
    let gen_after_abandon: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT consumer_generation FROM mailboxes WHERE id = ?1",
                    [&dst_takeover],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(gen_after_abandon as u64, take_gen + 1);
}
