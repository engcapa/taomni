//! Tests for the windowless Codex app-server stdio actor (TASK-09b).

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
        emit({"jsonrpc":"2.0","id":req_id,"method":"item/fileChange/requestApproval","params":{"threadId":"th-codex-1","turnId":f"turn-{turn_n}","itemId":f"item-{turn_n}","path":fname}})
        resp = json.loads(sys.stdin.readline())
        assert resp["id"] == req_id, f"ID mismatch: {resp}"
        if resp["result"]["decision"] == "accept":
            with open(os.path.join(os.getcwd(), fname), "w") as fh:
                fh.write("codex-wrote")
        emit({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"th-codex-1","turn":{"id":f"turn-{turn_n}","status":"completed"}}})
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

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "hosted only: requires a provisioned native Codex binary and enforced Linux isolation"]
async fn real_codex_binary_app_server_initialize_and_clean_stop() {
    // Never discover or run an operator's installed CLI or personal HOME in
    // the ordinary unit suite. Missing prerequisites are not a passing probe.
    let binary = PathBuf::from(
        std::env::var_os("TAOMNI_QA_CODEX_BINARY")
            .expect("provide a trusted standalone native Codex executable on the hosted runner"),
    );
    assert!(binary.is_absolute());
    let codex_bin = binary.canonicalize().unwrap();
    assert!(codex_bin.is_file());
    let fixture = super::super::provider_guard::ManagedLaunchFixture::new();
    let mut env = fixture.env.clone();
    env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
    let actor = CodexActor::spawn(CodexLaunchPlan {
        binary: codex_bin.to_string_lossy().into_owned(),
        worktree_cwd: fixture.cwd.clone(),
        attempt_epoch: 1,
        context_generation: 1,
        resume_thread_id: None,
        model: None,
        approval_policy: "on-request".into(),
        sandbox: "read-only".into(),
        proxy_url: None,
        extra_args: vec![],
        extra_env: env,
    })
    .await
    .unwrap();
    assert!(actor.stop().await.confirmed_exited);
    super::super::provider_home::remove_terminal_home(&fixture.profile, "d").unwrap();
}

#[tokio::test]
async fn decision_requires_completed_write_and_fails_on_broken_or_stalled_pipe() {
    use tokio::io::AsyncReadExt;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let answer = |tx: mpsc::UnboundedSender<OutboundFrame>| {
        tokio::spawn(async move { write_decision(&tx, "allow".to_owned()).await })
    };
    let result = answer(tx.clone());
    let frame = rx.recv().await.unwrap();
    assert!(!result.is_finished());
    let (mut pipe, mut peer) = tokio::io::duplex(16);
    frame.write(&mut pipe).await.unwrap();
    result.await.unwrap().unwrap();
    let mut buf = [0; 6];
    peer.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"allow\n");
    drop(peer);
    let result = answer(tx.clone());
    assert!(rx.recv().await.unwrap().write(&mut pipe).await.is_err());
    assert!(result.await.unwrap().is_err());

    let result = answer(tx);
    let frame = rx.recv().await.unwrap();
    let (mut pipe, _peer) = tokio::io::duplex(1);
    let write = frame.write(&mut pipe);
    tokio::pin!(write);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut write)
            .await
            .is_err()
    );
    assert!(!result.is_finished());
    result.abort();
    let _ = result.await;
    assert_eq!(
        write.await.unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
}
