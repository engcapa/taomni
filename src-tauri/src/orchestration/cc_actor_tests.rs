//! TASK-02 / D3 tests & shared harness for the windowless Claude Code single-writer actor.

use super::*;
use std::path::Path;
use std::time::Duration;

pub(super) fn write_fake_cc_script(dir: &Path) -> PathBuf {
    let script = dir.join("fake_cc.py");
    let code = r#"#!/usr/bin/env python3
import json, os, subprocess, sys

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def read_frame():
    line = sys.stdin.readline()
    return json.loads(line) if line else None

args = sys.argv[1:]
resume_id = args[args.index("--resume") + 1] if "--resume" in args and args.index("--resume") + 1 < len(args) else None
mode = os.environ.get("FAKE_CC_MODE", "normal")
session_id = "cc-sess-fresh-mismatch" if mode == "resume_mismatch" else os.environ.get("FAKE_CC_SESSION_ID", resume_id or "cc-sess-fixed-01")

with open(os.path.join(os.getcwd(), ".observed_cwd"), "w", encoding="utf-8") as fh:
    fh.write(os.getcwd())

def run_cli(sub_args):
    cli = os.environ["TAOMNI_QA_CLI"]
    profile = os.environ["TAOMNI_PROFILE_DIR"]
    with open(os.environ["TEST_LEASE_FILE"], "r", encoding="utf-8") as fh:
        lease = fh.read().strip()
    proc = subprocess.run(
        [cli, "orchestration", *sub_args, "--profile-dir", profile, "--lease-stdin", "--json"],
        input=lease + "\n", text=True, capture_output=True, check=True,
    )
    res = json.loads(proc.stdout.strip())
    assert res["ok"] is True, res

inited, turn_no = False, 0
while True:
    frame = read_frame()
    if frame is None:
        break
    if frame.get("type") == "control_request":
        if frame.get("request", {}).get("subtype") == "interrupt":
            emit({"type": "control_response", "response": {"subtype": "success", "request_id": frame.get("request_id")}})
            break
        continue
    if frame.get("type") != "user":
        continue
    turn_no += 1
    content = frame.get("message", {}).get("content", "")
    if not inited:
        emit({"type": "system", "subtype": "init", "session_id": session_id, "claude_code_version": "2.1.358-harness"})
        inited = True
    emit({"type": "user", "message": {"role": "user", "content": content}})
    if mode == "eof_mid_turn":
        emit({"type": "assistant", "message": {"content": [{"type": "text", "text": "partial before crash"}]}})
        sys.exit(0)
    if content.startswith("WRITE:"):
        fname = content.split(":", 1)[1].strip()
        emit({
            "type": "control_request", "request_id": f"perm-{turn_no}",
            "request": {"subtype": "can_use_tool", "tool_name": "Write", "tool_use_id": f"toolu_{turn_no}", "input": {"file_path": fname, "content": f"written-on-turn-{turn_no}"}},
        })
        resp = read_frame()
        if resp is None:
            sys.exit(1)
        inner = resp.get("response", {}).get("response", {})
        if inner.get("behavior") == "allow":
            with open(os.path.join(os.getcwd(), fname), "w", encoding="utf-8") as fh:
                fh.write(inner.get("updatedInput", {}).get("content", "ok"))
            emit({"type": "assistant", "message": {"content": [{"type": "text", "text": f"wrote {fname}"}], "usage": {"input_tokens": 120, "output_tokens": 25}}})
            emit({"type": "result", "subtype": "success", "is_error": False, "usage": {"input_tokens": 120, "output_tokens": 25}})
        else:
            emit({"type": "assistant", "message": {"content": [{"type": "text", "text": f"denied {fname}"}]}})
            emit({"type": "result", "subtype": "success", "is_error": False, "result": "denied"})
        continue
    if content.startswith("ASK_AND_PERM:"):
        run_cli(["ask", "--dispatch-id", os.environ["TEST_DISPATCH_ID"], "--body", "Confirm schema?"])
        emit({
            "type": "control_request", "request_id": "perm-hold-slot",
            "request": {"subtype": "can_use_tool", "tool_name": "Read", "tool_use_id": "toolu_hold", "input": {"file_path": "README.md"}},
        })
        assert read_frame() is not None
        emit({"type": "assistant", "message": {"content": [{"type": "text", "text": "asked_and_yielding"}]}})
        emit({"type": "result", "subtype": "success", "is_error": False, "usage": {"input_tokens": 80, "output_tokens": 15}})
        continue
    if content.startswith("ASK_LATE:"):
        run_cli(["ask", "--dispatch-id", os.environ["TEST_DISPATCH_ID"], "--body", "Late answer question?"])
        emit({"type": "assistant", "message": {"content": [{"type": "text", "text": "waiting_late_answer"}]}})
        emit({"type": "result", "subtype": "success", "is_error": False})
        continue
    if content.startswith("ANSWER_RESIDENT:"):
        answer_text = content.split(":", 1)[1].strip()
        with open(os.path.join(os.getcwd(), "received_answers.log"), "a", encoding="utf-8") as fh:
            fh.write(f"resident|{os.getpid()}|{session_id}|{answer_text}\n")
        emit({"type": "result", "subtype": "success", "is_error": False})
        continue
    if content.startswith("ANSWER:"):
        answer_text = content.split(":", 1)[1].strip()
        with open(os.path.join(os.getcwd(), "received_answers.log"), "a", encoding="utf-8") as fh:
            fh.write(f"{session_id}|{answer_text}\n")
        run_cli(["worker-done", "--task-id", os.environ["TEST_TASK_ID"], "--dispatch-id", os.environ["TEST_DISPATCH_ID"], "--revision", os.environ["TEST_TASK_REVISION"], "--outcome", "succeeded"])
        emit({"type": "result", "subtype": "success", "is_error": False})
        continue
    if content.startswith("DO_B_AND_DONE"):
        with open(os.path.join(os.getcwd(), "b_ran.txt"), "w", encoding="utf-8") as fh:
            fh.write("task-b-executed")
        run_cli(["worker-done", "--task-id", os.environ["TEST_TASK_ID"], "--dispatch-id", os.environ["TEST_DISPATCH_ID"], "--revision", os.environ["TEST_TASK_REVISION"], "--outcome", "succeeded"])
        emit({"type": "result", "subtype": "success", "is_error": False})
        continue
    emit({"type": "assistant", "message": {"content": [{"type": "text", "text": f"echo:{content}"}]}})
    emit({"type": "result", "subtype": "success", "is_error": False})
"#;
    std::fs::write(&script, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

pub(super) async fn recv_until<F>(
    rx: &mut broadcast::Receiver<AdapterEventEnvelope>,
    mut pred: F,
) -> AdapterEventEnvelope
where
    F: FnMut(&AdapterEvent) -> bool,
{
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let env = rx.recv().await.expect("adapter event channel closed");
            if pred(&env.event) {
                return env;
            }
        }
    })
    .await
    .expect("timed out waiting for expected adapter event")
}

#[tokio::test]
async fn d3_two_turn_resident_permissions_resume_and_eof_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("worktree-a");
    std::fs::create_dir_all(&wt).unwrap();
    let script = write_fake_cc_script(dir.path());

    let actor = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt.clone(),
        attempt_epoch: 1,
        context_generation: 1,
        resume_session_id: None,
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![("FAKE_CC_SESSION_ID".into(), "cc-sess-d3".into())],
    })
    .await
    .unwrap();
    let mut rx = actor.subscribe();

    // Turn 1: Allow once -> file is written inside explicit worktree cwd.
    let turn1 = actor.submit_prompt("WRITE:allowed.txt").await.unwrap();
    let init = recv_until(&mut rx, |e| matches!(e, AdapterEvent::Initialized { .. })).await;
    assert_eq!(init.session_ref, "cc-sess-d3");
    let accepted = recv_until(&mut rx, |e| {
        matches!(e, AdapterEvent::PromptAccepted { .. })
    })
    .await;
    assert_eq!(
        accepted.event,
        AdapterEvent::PromptAccepted { turn_id: turn1 }
    );
    let _ = recv_until(&mut rx, |e| {
        matches!(e, AdapterEvent::RequiresAction { .. })
    })
    .await;
    let key1 = actor.pending_permissions()[0].key.clone();
    assert_eq!(key1.tool_call_id.as_deref(), Some("toolu_1"));

    // Wrong actor_generation must be rejected.
    let mut stale_key = key1.clone();
    stale_key.actor_generation = 99;
    assert_eq!(
        actor
            .answer_permission(
                &stale_key,
                PermissionDecision::AllowOnce {
                    updated_input: None
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleRevision
    );

    // First valid allow succeeds; duplicate decision is rejected.
    actor
        .answer_permission(
            &key1,
            PermissionDecision::AllowOnce {
                updated_input: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        actor
            .answer_permission(
                &key1,
                PermissionDecision::AllowOnce {
                    updated_input: None
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );

    let end1 = recv_until(&mut rx, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert_eq!(
        end1.event,
        AdapterEvent::ForegroundEnded {
            stop_reason: "success".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(wt.join("allowed.txt")).unwrap(),
        "written-on-turn-1"
    );
    assert_eq!(
        std::fs::read_to_string(wt.join(".observed_cwd")).unwrap(),
        wt.to_string_lossy()
    );

    // Turn 2 on SAME resident process & SAME session: Deny once -> NO file created.
    actor.submit_prompt("WRITE:denied.txt").await.unwrap();
    let _ = recv_until(&mut rx, |e| {
        matches!(e, AdapterEvent::RequiresAction { .. })
    })
    .await;
    let key2 = actor.pending_permissions()[0].key.clone();
    actor
        .answer_permission(
            &key2,
            PermissionDecision::DenyOnce {
                message: "user denied write".into(),
            },
        )
        .await
        .unwrap();
    let end2 = recv_until(&mut rx, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert_eq!(end2.session_ref, "cc-sess-d3");
    assert!(!wt.join("denied.txt").exists());
    assert!(actor.stop().await.confirmed_exited);

    // Explicit --resume with matching session_id succeeds.
    let resumed = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt.clone(),
        attempt_epoch: 2,
        context_generation: 2,
        resume_session_id: Some("cc-sess-d3".into()),
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![],
    })
    .await
    .unwrap();
    let mut rx_r = resumed.subscribe();
    resumed.submit_prompt("hello resumed").await.unwrap();
    let _ = recv_until(&mut rx_r, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert_eq!(
        resumed.verify_resume_session().await.unwrap(),
        ResumeOutcome::Resumed
    );
    assert!(resumed.stop().await.confirmed_exited);

    // Explicit --resume mismatch -> ContextMissing (never silent new session).
    let mismatched = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt.clone(),
        attempt_epoch: 3,
        context_generation: 3,
        resume_session_id: Some("cc-sess-d3".into()),
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![("FAKE_CC_MODE".into(), "resume_mismatch".into())],
    })
    .await
    .unwrap();
    let mut rx_m = mismatched.subscribe();
    mismatched.submit_prompt("hello lost").await.unwrap();
    let disc = recv_until(&mut rx_m, |e| {
        matches!(e, AdapterEvent::Disconnected { .. })
    })
    .await;
    assert_eq!(
        disc.event,
        AdapterEvent::Disconnected {
            reason: "resume_session_id_mismatch".into()
        }
    );
    assert_eq!(
        mismatched.verify_resume_session().await.unwrap(),
        ResumeOutcome::ContextMissing
    );

    // EOF before result -> Disconnected + Unverifiable.
    let crashing = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt.clone(),
        attempt_epoch: 4,
        context_generation: 4,
        resume_session_id: None,
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![("FAKE_CC_MODE".into(), "eof_mid_turn".into())],
    })
    .await
    .unwrap();
    let mut rx_c = crashing.subscribe();
    crashing.submit_prompt("crash now").await.unwrap();
    let disc_eof = recv_until(&mut rx_c, |e| {
        matches!(e, AdapterEvent::Disconnected { .. })
    })
    .await;
    assert_eq!(
        disc_eof.event,
        AdapterEvent::Disconnected {
            reason: "eof_before_result".into()
        }
    );
    assert_eq!(crashing.liveness(), LivenessState::Unverifiable);
    assert!(crashing.stop().await.confirmed_exited);
}

#[tokio::test]
async fn real_claude_binary_handshake_and_auth_classification() {
    let Some(claude_bin) = crate::agent::cc_bridge::find_claude_binary() else {
        return;
    };
    let wt = tempfile::tempdir().unwrap();
    // R4-08: Use the EXACT shared production launch plan (`permission_prompts_host: true`, `restricted: true`).
    let plan = crate::orchestration::supervisor_actors::build_claude_launch_plan(
        claude_bin,
        wt.path().to_path_buf(),
        1,
        1,
        None,
        None,
        true,
        None,
        vec![],
    );
    assert!(plan.permission_prompts_host && plan.restricted);
    let actor = CcActor::spawn(plan).await.unwrap();
    let mut rx = actor.subscribe();
    actor.submit_prompt("Reply with OK").await.unwrap();
    let init = recv_until(&mut rx, |e| matches!(e, AdapterEvent::Initialized { .. })).await;
    assert!(
        !init.session_ref.is_empty(),
        "real claude must emit session_id"
    );
    let end = recv_until(&mut rx, |e| {
        matches!(
            e,
            AdapterEvent::ForegroundEnded { .. } | AdapterEvent::Disconnected { .. }
        )
    })
    .await;
    match end.event {
        AdapterEvent::ForegroundEnded { stop_reason } => {
            if stop_reason == "authentication_failed" {
                assert_eq!(
                    actor.resume_mismatch(),
                    Some(ResumeOutcome::AuthenticationRequired)
                );
            }
        }
        other => panic!("unexpected real claude termination: {other:?}"),
    }
    assert!(actor.stop().await.confirmed_exited);
}
