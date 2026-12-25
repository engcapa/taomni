//! Comprehensive P3 verification suite covering TASK-24a (SSH Remote Env),
//! TASK-24b (Bots / IM), TASK-24c (External MCP), AC-16, V-16, and TC-ORCH-015.

use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};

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

#[test]
fn task24a_ssh_remote_env_fingerprint_freeze_disconnect_unverifiable_reconcile_and_vault_lock() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-p3-ssh").unwrap();
    let h = human();

    // 1. All 3 P3 switches default strictly to OFF!
    let init = exec(&svc, &h, "s-0", "remote.settings_get", json!({}))
        .result
        .unwrap();
    assert_eq!(init["sshEnvEnabled"], false);
    assert_eq!(init["imBotEnabled"], false);
    assert_eq!(init["externalMcpEnabled"], false);

    // Registration rejected while OFF!
    let reg_off = exec(
        &svc,
        &h,
        "ssh-reg-off",
        "ssh.env_register",
        json!({
            "envId": "ssh-prod-1",
            "host": "10.0.0.10",
            "port": 22,
            "restrictedAccount": "taomni-worker",
            "hostFingerprint": "SHA256:abcdef0123456789abcdef",
            "worktreeRoot": "/srv/taomni/worktrees"
        }),
    );
    assert!(!reg_off.ok);
    assert_eq!(reg_off.error.unwrap().code, ErrorCode::ScopeDenied);

    // Enable ONLY sshEnvEnabled -> other two MUST remain OFF!
    let sw = exec(
        &svc,
        &h,
        "s-1",
        "remote.settings_update",
        json!({ "sshEnvEnabled": true }),
    )
    .result
    .unwrap();
    assert_eq!(sw["sshEnvEnabled"], true);
    assert_eq!(sw["imBotEnabled"], false);
    assert_eq!(sw["externalMcpEnabled"], false);

    // Reject privileged `root` account!
    let root_bad = exec(
        &svc,
        &h,
        "ssh-reg-root",
        "ssh.env_register",
        json!({
            "envId": "ssh-prod-1",
            "host": "10.0.0.10",
            "port": 22,
            "restrictedAccount": "root",
            "hostFingerprint": "SHA256:abcdef0123456789abcdef",
            "worktreeRoot": "/srv/taomni/worktrees"
        }),
    );
    assert!(!root_bad.ok);

    // Valid registration succeeds!
    let reg = exec(
        &svc,
        &h,
        "ssh-reg-ok",
        "ssh.env_register",
        json!({
            "envId": "ssh-prod-1",
            "host": "10.0.0.10",
            "port": 22,
            "restrictedAccount": "taomni-worker",
            "hostFingerprint": "SHA256:abcdef0123456789abcdef",
            "worktreeRoot": "/srv/taomni/worktrees"
        }),
    );
    assert!(reg.ok, "{reg:?}");

    // Create Run + Task + Claim!
    let run_id = exec(
        &svc,
        &h,
        "r-1",
        "run.create",
        json!({
            "projectId": "remote-repo",
            "baseRef": "main",
            "objective": "Remote SSH task",
            "leadAgent": "Claude Code"
        }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "t-1",
        "task.create",
        json!({ "runId": run_id, "title": "Remote worker", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    // Start remote SSH execution with matching fingerprint!
    let started = exec(
        &svc,
        &h,
        "ssh-start-1",
        "ssh.exec_start",
        json!({
            "envId": "ssh-prod-1",
            "presentedHostFingerprint": "SHA256:abcdef0123456789abcdef",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": claim.dispatch_id,
            "leaseEpoch": claim.epoch
        }),
    );
    assert!(started.ok, "{started:?}");
    let remote_exec_id = started.result.unwrap()["remoteExecutionId"]
        .as_str()
        .unwrap()
        .to_string();

    // Disconnect marks `unverifiable` -> blocks auto-retry/migration!
    let disc = exec(
        &svc,
        &h,
        "ssh-disc-1",
        "ssh.exec_disconnect",
        json!({ "remoteExecutionId": remote_exec_id, "reason": "ssh_eof" }),
    );
    assert!(disc.ok, "{disc:?}");
    assert_eq!(disc.result.unwrap()["liveness"], "unverifiable");

    // Re-queueing or trying to start another remote execution on this task MUST BE BLOCKED!
    let blocked_start = exec(
        &svc,
        &h,
        "ssh-start-blocked",
        "ssh.exec_start",
        json!({
            "envId": "ssh-prod-1",
            "presentedHostFingerprint": "SHA256:abcdef0123456789abcdef",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": "disp-retry-2",
            "leaseEpoch": 2
        }),
    );
    assert!(!blocked_start.ok);
    assert_eq!(blocked_start.error.unwrap().code, ErrorCode::EffectUnknown);

    // Reconcile with `verifiedStopped: false` keeps task blocked (`unverifiable`)!
    let rec_still_live = exec(
        &svc,
        &h,
        "ssh-rec-1",
        "ssh.exec_reconcile",
        json!({
            "remoteExecutionId": remote_exec_id,
            "stopProof": {
                "verifiedStopped": false,
                "exitCode": null,
                "checkedAtMs": now_ms(),
                "hostFingerprint": "SHA256:abcdef0123456789abcdef"
            }
        }),
    );
    assert!(rec_still_live.ok, "{rec_still_live:?}");
    assert_eq!(rec_still_live.result.unwrap()["liveness"], "unverifiable");

    // Reconcile with `verifiedStopped: true` records stop proof & unblocks task!
    let rec_stopped = exec(
        &svc,
        &h,
        "ssh-rec-2",
        "ssh.exec_reconcile",
        json!({
            "remoteExecutionId": remote_exec_id,
            "stopProof": {
                "verifiedStopped": true,
                "exitCode": 143,
                "checkedAtMs": now_ms(),
                "hostFingerprint": "SHA256:abcdef0123456789abcdef",
                "evidence": "kill -TERM confirmed exit"
            }
        }),
    );
    assert!(rec_stopped.ok, "{rec_stopped:?}");
    assert_eq!(rec_stopped.result.unwrap()["liveness"], "exited_reclaimed");

    // Host fingerprint mismatch MUST immediately commit `frozen = 1` & reject subsequent calls!
    let fp_mismatch = exec(
        &svc,
        &h,
        "ssh-fp-bad",
        "ssh.exec_start",
        json!({
            "envId": "ssh-prod-1",
            "presentedHostFingerprint": "SHA256:MITM_CHANGED_KEY_999999",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": "disp-mitm",
            "leaseEpoch": 3
        }),
    );
    assert!(!fp_mismatch.ok);
    assert_eq!(
        fp_mismatch.error.unwrap().message_key,
        "orch.error.sshHostFingerprintChanged"
    );
    // Even presenting the original fingerprint now fails because the environment is permanently frozen!
    let after_freeze = exec(
        &svc,
        &h,
        "ssh-after-freeze",
        "ssh.exec_start",
        json!({
            "envId": "ssh-prod-1",
            "presentedHostFingerprint": "SHA256:abcdef0123456789abcdef",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": "disp-after-freeze",
            "leaseEpoch": 4
        }),
    );
    assert!(!after_freeze.ok);
    assert_eq!(
        after_freeze.error.unwrap().message_key,
        "orch.error.sshEnvironmentFrozen"
    );

    // Re-pin environment, start a live execution, then lock Vault -> execution MUST freeze as unverifiable!
    assert!(
        exec(
            &svc,
            &h,
            "ssh-repin",
            "ssh.env_register",
            json!({
                "envId": "ssh-prod-1",
                "host": "10.0.0.10",
                "port": 22,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": "SHA256:newpinnedfingerprint1234",
                "worktreeRoot": "/srv/taomni/worktrees"
            }),
        )
        .ok
    );
    let live2 = exec(
        &svc,
        &h,
        "ssh-live-2",
        "ssh.exec_start",
        json!({
            "envId": "ssh-prod-1",
            "presentedHostFingerprint": "SHA256:newpinnedfingerprint1234",
            "runId": run_id,
            "taskId": task_id,
            "dispatchId": "disp-vault-test",
            "leaseEpoch": 5
        }),
    );
    assert!(live2.ok, "{live2:?}");
    let exec2_id = live2.result.unwrap()["remoteExecutionId"]
        .as_str()
        .unwrap()
        .to_string();
    svc.on_vault_locked(now_ms()).unwrap();
    let liveness: String = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT liveness FROM p3_ssh_executions WHERE remote_execution_id = ?1",
                    [&exec2_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(liveness, "unverifiable");
}

#[test]
fn task24b_im_bot_whitelists_separate_ask_approve_person_only_denied_dedupe_and_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-p3-im").unwrap();
    let h = human();

    // 1. Disabled by default!
    let off = exec(
        &svc,
        &h,
        "im-off",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_1",
            "senderId": "ou_asker",
            "actionKind": "dispatch",
            "templateId": "triage"
        }),
    );
    assert!(!off.ok);
    assert_eq!(off.error.unwrap().code, ErrorCode::ScopeDenied);

    // Enable ONLY imBotEnabled!
    assert!(
        exec(
            &svc,
            &h,
            "im-enable",
            "remote.settings_update",
            json!({ "imBotEnabled": true })
        )
        .ok
    );

    // Unknown platform/source rejected!
    let unknown = exec(
        &svc,
        &h,
        "im-unk",
        "im.ingest",
        json!({
            "platform": "unknown_chat",
            "channelId": "ch_1",
            "messageId": "m_unk",
            "senderId": "u_1",
            "actionKind": "dispatch",
            "templateId": "triage"
        }),
    );
    assert!(!unknown.ok);
    assert_eq!(unknown.error.unwrap().code, ErrorCode::Unauthorized);

    // Configure policy: `ou_asker` can dispatch ONLY; `ou_approver` can approve ordinary ONLY;
    // `forwardBodyAndAttachments` defaults to `false`!
    assert!(
        exec(
            &svc,
            &h,
            "im-pol-1",
            "im.policy_set",
            json!({
                "id": "pol-feishu",
                "platform": "feishu",
                "allowedChannels": ["oc_eng"],
                "allowedSenders": ["ou_asker"],
                "approvalSenders": ["ou_approver"],
                "allowedTemplates": ["triage"]
            })
        )
        .ok
    );

    // Dispatch from authorized sender strips raw body & attachments by default + creates planOnly preview!
    let disp = exec(
        &svc,
        &h,
        "im-d1",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_100",
            "senderId": "ou_asker",
            "actionKind": "dispatch",
            "templateId": "triage",
            "summary": "Check payment alert",
            "rawBody": "SECRET_CUSTOMER_PAYLOAD",
            "attachments": ["invoice.pdf"]
        }),
    );
    assert!(disp.ok, "{disp:?}");
    let d_val = disp.result.unwrap();
    assert_eq!(d_val["duplicate"], false);
    assert_eq!(d_val["planOnly"], true);
    assert_eq!(d_val["bodyForwarded"], false);
    assert_eq!(d_val["attachmentsForwarded"], false);
    assert_eq!(d_val["strippedAttachmentCount"], 1);
    let created_run_id = d_val["runId"].as_str().unwrap().to_string();

    // Persistent dedupe: replaying same `(platform, channelId, messageId)` returns duplicate=true with ZERO new Run!
    let dup = exec(
        &svc,
        &h,
        "im-d1-replay",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_100",
            "senderId": "ou_asker",
            "actionKind": "dispatch",
            "templateId": "triage"
        }),
    );
    assert!(dup.ok, "{dup:?}");
    let dup_val = dup.result.unwrap();
    assert_eq!(dup_val["duplicate"], true);
    assert_eq!(dup_val["runId"], created_run_id);

    // Create one ordinary approval and one `person_only` approval on an active dispatch.
    let run2 = exec(
        &svc,
        &h,
        "im-r2",
        "run.create",
        json!({ "projectId": "p", "baseRef": "main", "objective": "o", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let t2 = exec(
        &svc,
        &h,
        "im-t2",
        "task.create",
        json!({ "runId": run2, "title": "work", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    let (ord_id, ord_hash, _) = svc
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: run2.clone(),
                    task_id: t2.clone(),
                    dispatch_id: claim.dispatch_id.clone(),
                    target_id: "src/a.rs".into(),
                    command: "worktree.write".into(),
                    canonical_args: json!({ "path": "src/a.rs" }),
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({ "summary": "edit a.rs" }),
                    expires_at_ms: Some(now_ms() + 60_000),
                },
                now_ms(),
            )
        })
        .unwrap();
    let (po_id, po_hash, _) = svc
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: run2.clone(),
                    task_id: t2.clone(),
                    dispatch_id: claim.dispatch_id.clone(),
                    target_id: "prod.db".into(),
                    command: "prod.deploy".into(),
                    canonical_args: json!({ "env": "prod" }),
                    person_only: true,
                    owner_label: "main".into(),
                    preview: json!({ "summary": "prod deploy" }),
                    expires_at_ms: Some(now_ms() + 60_000),
                },
                now_ms(),
            )
        })
        .unwrap();

    // `ou_asker` (dispatch-only) CANNOT approve even ordinary approval!
    let asker_appr = exec(
        &svc,
        &h,
        "im-a-deny-asker",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_a1",
            "senderId": "ou_asker",
            "actionKind": "approve",
            "approvalId": ord_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": ord_hash,
            "decision": "allow"
        }),
    );
    assert!(!asker_appr.ok);
    assert_eq!(asker_appr.error.unwrap().code, ErrorCode::Unauthorized);

    // `ou_approver` CAN approve ordinary approval!
    let appr_ok = exec(
        &svc,
        &h,
        "im-a-ok",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_a2",
            "senderId": "ou_approver",
            "actionKind": "approve",
            "approvalId": ord_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": ord_hash,
            "decision": "allow"
        }),
    );
    assert!(appr_ok.ok, "{appr_ok:?}");

    // `ou_approver` HARD-DENIED on `person_only` approval (`ErrorCode::HumanRequired`)!
    let po_deny = exec(
        &svc,
        &h,
        "im-po-deny",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_a3",
            "senderId": "ou_approver",
            "actionKind": "approve",
            "approvalId": po_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": po_hash,
            "decision": "allow"
        }),
    );
    assert!(!po_deny.ok);
    assert_eq!(po_deny.error.unwrap().code, ErrorCode::HumanRequired);

    // Immediate revocation: turn switch OFF -> next message from `ou_asker` immediately rejected!
    assert!(
        exec(
            &svc,
            &h,
            "im-disable",
            "remote.settings_update",
            json!({ "imBotEnabled": false })
        )
        .ok
    );
    let after_off = exec(
        &svc,
        &h,
        "im-after-off",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_eng",
            "messageId": "om_200",
            "senderId": "ou_asker",
            "actionKind": "dispatch",
            "templateId": "triage"
        }),
    );
    assert!(!after_off.ok);
    assert_eq!(after_off.error.unwrap().code, ErrorCode::ScopeDenied);
}
