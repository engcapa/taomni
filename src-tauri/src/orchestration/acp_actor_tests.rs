use super::super::adapters::validate_acp_permission_choice;
use super::*;
use std::path::Path;

fn write_fake_acp(dir: &Path) -> PathBuf {
    let script = dir.join("fake_acp.py");
    let code = r#"#!/usr/bin/env python3
import json, os, sys
def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
ver = int(os.environ.get("FAKE_ACP_VER", "1"))
load_ok = os.environ.get("FAKE_ACP_LOAD", "0") == "1"
for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    m, mid = msg.get("method"), msg.get("id")
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":ver,"agentInfo":{"name":"fake-acp","version":"1.2"},"agentCapabilities":{"loadSession":load_ok}}})
    elif m == "session/new":
        emit({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"acp-s1"}})
    elif m == "session/prompt":
        txt = msg["params"]["prompt"][0]["text"]
        if txt.startswith("WRITE:"):
            fname = txt.split(":",1)[1]
            emit({"jsonrpc":"2.0","id":"perm-acp-1","method":"session/request_permission","params":{"sessionId":"acp-s1","toolCall":{"toolCallId":"tc-1","title":"Write"},"options":[{"optionId":"once-47","kind":"allow_once"},{"optionId":"allow_once","kind":"allow_always"},{"optionId":"deny-12","kind":"reject_once"}]}})
            resp = json.loads(sys.stdin.readline())
            opt = resp["result"]["outcome"]["optionId"]
            if opt == "once-47":
                with open(os.path.join(os.getcwd(), fname), "w") as fh:
                    fh.write("acp-wrote")
        emit({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}})
"#;
    std::fs::write(&script, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[tokio::test]
async fn acp_v1_two_turns_resident_only_permission_guard_and_v2_mismatch_rejection() {
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("wt-acp");
    std::fs::create_dir_all(&wt).unwrap();
    let bin = write_fake_acp(dir.path());

    // Requesting ACP v2 against a v1 server MUST fail negotiation (never masquerade!).
    let mismatch = AcpActor::spawn(AcpLaunchPlan {
        binary: bin.to_string_lossy().into_owned(),
        args: vec![],
        worktree_cwd: wt.clone(),
        requested_version: AcpProtocolVersion::V2,
        attempt_epoch: 1,
        context_generation: 1,
        proxy_url: None,
        extra_env: vec![("FAKE_ACP_VER".into(), "1".into())],
    })
    .await;
    assert_eq!(mismatch.err().unwrap().code, ErrorCode::Conflict);

    // ACP v1 without loadSession -> resident_only; explicit resume returns Incompatible!
    let actor = Arc::new(
        AcpActor::spawn(AcpLaunchPlan {
            binary: bin.to_string_lossy().into_owned(),
            args: vec![],
            worktree_cwd: wt.clone(),
            requested_version: AcpProtocolVersion::V1,
            attempt_epoch: 1,
            context_generation: 1,
            proxy_url: None,
            extra_env: vec![
                ("FAKE_ACP_VER".into(), "1".into()),
                ("FAKE_ACP_LOAD".into(), "0".into()),
            ],
        })
        .await
        .unwrap(),
    );
    assert_eq!(actor.negotiated().unwrap().resume_strategy, "resident_only");
    assert_eq!(
        actor
            .ensure_session(Some("old-sid"), &wt.to_string_lossy())
            .await
            .unwrap()
            .1,
        ResumeOutcome::Incompatible
    );
    let (sid, _) = actor
        .ensure_session(None, &wt.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(sid, "acp-s1");

    // Turn 1: auto-picking allow_always is denied; explicit allow_once writes file on disk.
    let mut rx = actor.subscribe();
    let actor_prompt = actor.clone();
    let prompt_task = tokio::spawn(async move { actor_prompt.prompt("WRITE:acp_ok.txt").await });
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::RequiresAction { .. }
        ) {
            break;
        }
    }
    let k1 = actor.pending_permissions()[0].key.clone();
    // Calling allow_always without user_explicitly_chose_always is blocked!
    assert_eq!(
        validate_acp_permission_choice(
            &["allow_once".into(), "allow_always".into()],
            "allow_always",
            false
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
    actor
        .answer_permission(&k1, "once-47", false)
        .await
        .unwrap();
    assert_eq!(prompt_task.await.unwrap().unwrap(), "end_turn");
    assert_eq!(
        std::fs::read_to_string(wt.join("acp_ok.txt")).unwrap(),
        "acp-wrote"
    );

    // Turn 2: reject_once leaves disk clean.
    let actor_prompt2 = actor.clone();
    let prompt_task2 = tokio::spawn(async move { actor_prompt2.prompt("WRITE:acp_no.txt").await });
    loop {
        if matches!(
            rx.recv().await.unwrap().event,
            AdapterEvent::RequiresAction { .. }
        ) {
            break;
        }
    }
    let k2 = actor.pending_permissions()[0].key.clone();
    actor
        .answer_permission(&k2, "deny-12", false)
        .await
        .unwrap();
    assert_eq!(prompt_task2.await.unwrap().unwrap(), "end_turn");
    assert!(!wt.join("acp_no.txt").exists());
    assert!(actor.stop().await.confirmed_exited);
}
