//! Tests for windowless Codex `app-server --stdio` bidirectional actor (TASK-09b).

use super::*;
use std::path::Path;

fn write_fake_codex(dir: &Path) -> PathBuf {
    let script = dir.join("fake_codex.py");
    let code = r#"#!/usr/bin/env python3
import json, os, sys
def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
turn_n = 0
for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":mid,"result":{"userAgent":"codex-0.180-harness"}})
    elif m == "thread/start":
        emit({"jsonrpc":"2.0","id":mid,"result":{"thread":{"id":"th-codex-1"}}})
    elif m == "thread/resume":
        tid = msg.get("params",{}).get("threadId")
        if tid == "th-codex-1":
            emit({"jsonrpc":"2.0","id":mid,"result":{"thread":{"id":"th-codex-1"}}})
        else:
            emit({"jsonrpc":"2.0","id":mid,"error":{"code":-32004,"message":"thread not found"}})
    elif m == "turn/start":
        turn_n += 1
        text = msg["params"]["input"][0]["text"]
        emit({"jsonrpc":"2.0","id":mid,"result":{"turn":{"id":f"turn-{turn_n}"}}})
        # Turn 1 uses numeric server request ID; Turn 2 uses string server request ID!
        req_id = 700 + turn_n if turn_n == 1 else f"str-req-{turn_n}"
        fname = text.split(":",1)[1]
        emit({"jsonrpc":"2.0","id":req_id,"method":"item/fileChange/requestApproval","params":{"itemId":f"item-{turn_n}","path":fname}})
        resp = json.loads(sys.stdin.readline())
        assert resp["id"] == req_id, f"ID mismatch: {resp}"
        if resp["result"]["decision"] == "accept":
            with open(os.path.join(os.getcwd(), fname), "w") as fh:
                fh.write("codex-wrote")
        emit({"jsonrpc":"2.0","method":"turn/completed","params":{"turn":{"id":f"turn-{turn_n}","status":"completed"}}})
    elif m == "turn/interrupt":
        emit({"jsonrpc":"2.0","id":mid,"result":{}})
"#;
    std::fs::write(&script, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[tokio::test]
async fn codex_actor_two_turns_string_and_numeric_ids_deny_write_and_resume_failure() {
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("wt-codex");
    std::fs::create_dir_all(&wt).unwrap();
    let bin = write_fake_codex(dir.path());

    let actor = CodexActor::spawn(CodexLaunchPlan {
        binary: bin.to_string_lossy().into_owned(),
        worktree_cwd: wt.clone(),
        attempt_epoch: 1,
        context_generation: 1,
        resume_thread_id: None,
        model: None,
        approval_policy: "on-request".into(),
        sandbox: "workspace-write".into(),
        proxy_url: None,
        extra_args: vec!["--fake".into()],
        extra_env: vec![],
    })
    .await
    .unwrap();
    let mut rx = actor.subscribe();

    // Missing thread on explicit resume returns ContextMissing (never silently starts new thread!).
    let (_, missing) = actor
        .start_or_resume_thread(
            Some("th-lost"),
            &wt.to_string_lossy(),
            "on-request",
            "workspace-write",
        )
        .await
        .unwrap();
    assert_eq!(missing, ResumeOutcome::ContextMissing);

    // Start real thread + Turn 1 (numeric request id 701 -> allow -> file written).
    let (tid, outcome) = actor
        .start_or_resume_thread(None, &wt.to_string_lossy(), "on-request", "workspace-write")
        .await
        .unwrap();
    assert_eq!(tid, "th-codex-1");
    assert_eq!(outcome, ResumeOutcome::Resumed);
    actor.start_turn("WRITE:ok.txt").await.unwrap();
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::RequiresAction { .. }
        ) {
            break;
        }
    }
    let k1 = actor.pending_permissions()[0].key.clone();
    actor
        .answer_permission(
            &k1,
            PermissionDecision::AllowOnce {
                updated_input: None,
            },
        )
        .await
        .unwrap();
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::ForegroundEnded { .. }
        ) {
            break;
        }
    }
    assert_eq!(
        std::fs::read_to_string(wt.join("ok.txt")).unwrap(),
        "codex-wrote"
    );

    // Turn 2 (string request id "str-req-2" -> deny -> file NOT written).
    actor.start_turn("WRITE:no.txt").await.unwrap();
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::RequiresAction { .. }
        ) {
            break;
        }
    }
    let k2 = actor.pending_permissions()[0].key.clone();
    assert_eq!(k2.provider_request_id, "str-req-2");
    actor
        .answer_permission(
            &k2,
            PermissionDecision::DenyOnce {
                message: "no".into(),
            },
        )
        .await
        .unwrap();
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::ForegroundEnded { .. }
        ) {
            break;
        }
    }
    assert!(!wt.join("no.txt").exists());
    assert!(actor.stop().await.confirmed_exited);
}

#[tokio::test]
async fn real_codex_binary_app_server_initialize_and_clean_stop() {
    let Ok(codex_bin) = which::which("codex") else {
        return;
    };
    let wt = tempfile::tempdir().unwrap();
    let actor = CodexActor::spawn(CodexLaunchPlan {
        binary: codex_bin.to_string_lossy().into_owned(),
        worktree_cwd: wt.path().to_path_buf(),
        attempt_epoch: 1,
        context_generation: 1,
        resume_thread_id: None,
        model: None,
        approval_policy: "on-request".into(),
        sandbox: "read-only".into(),
        proxy_url: None,
        extra_args: vec![],
        extra_env: vec![],
    })
    .await
    .unwrap();
    assert!(actor.stop().await.confirmed_exited);
}
