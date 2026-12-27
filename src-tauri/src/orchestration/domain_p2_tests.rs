//! Tests for P2 domain executors, hard-forbidden action guard, and verified resumable download (TASK-22a–d).

use super::*;
use sha2::{Digest, Sha256};

#[test]
fn hard_forbidden_and_p2_domains_enforce_all_security_gates() {
    for forbidden in [
        "clipboard.read",
        "sockscap.redirect",
        "rdp.input",
        "vnc.input",
        "vault.request_fill",
        "vault.fill_plaintext",
        "mfa.read_secret",
        "mfa.fill_plaintext",
        "server.bind_wildcard",
        "backup.restore",
        "backup.delete",
    ] {
        assert_eq!(
            check_hard_forbidden_action(forbidden, &json!({}))
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
    }
    assert_eq!(
        check_hard_forbidden_action("session.delete", &json!({"environment":"production"}))
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        check_hard_forbidden_action(
            "server.start",
            &json!({"bindAddr":"0.0.0.0","serviceKind":"http"})
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        check_hard_forbidden_action(
            "server.start",
            &json!({"bindAddr":"127.0.0.1","serviceKind":"ftp"})
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );

    assert_eq!(
        execute_p2_infra_action(
            "storage.presign",
            &json!({"method":"PUT","ttlSecs":60,"objectKey":"reports/a.csv"}),
            true,
            true,
            Some("reports/")
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        execute_p2_infra_action(
            "storage.presign",
            &json!({"method":"GET","ttlSecs":300,"objectKey":"reports/a.csv"}),
            true,
            true,
            Some("reports/")
        )
        .unwrap_err()
        .code,
        ErrorCode::ToolUnavailable
    );
    // Real on-disk document.edit draft + undo backup AND real zip extraction with zip-slip rejection!
    let tmp = tempfile::tempdir().unwrap();
    let doc_path = tmp.path().join("notes.md");
    std::fs::write(&doc_path, "v1-content").unwrap();
    let edit_res = execute_p2_infra_action(
        "document.edit",
        &json!({
            "worktreeRoot": tmp.path().to_string_lossy(),
            "path": "notes.md",
            "content": "v2-updated"
        }),
        true,
        true,
        None,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&doc_path).unwrap(), "v2-updated");
    let undo_p = edit_res["undoBackupPath"].as_str().unwrap();
    assert_eq!(std::fs::read_to_string(undo_p).unwrap(), "v1-content");

    // Real zip archive extraction + zip-slip rejection!
    let zip_path = tmp.path().join("sample.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("sub/ok.txt", opts).unwrap();
        std::io::Write::write_all(&mut zw, b"extracted-ok").unwrap();
        zw.finish().unwrap();
    }
    let out_dir = tmp.path().join("out");
    let ext_res = execute_p2_infra_action(
        "archive.extract",
        &json!({
            "archivePath": zip_path.to_string_lossy(),
            "destDir": out_dir.to_string_lossy()
        }),
        true,
        true,
        None,
    )
    .unwrap();
    assert_eq!(ext_res["extractedFiles"], json!(["sub/ok.txt"]));
    assert_eq!(
        std::fs::read_to_string(out_dir.join("sub/ok.txt")).unwrap(),
        "extracted-ok"
    );
    assert_eq!(
        execute_p2_infra_action(
            "archive.extract",
            &json!({"entryPath": "../escape.txt"}),
            true,
            true,
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        execute_p2_infra_action("dap.evaluate", &json!({}), false, false, None)
            .unwrap_err()
            .code,
        ErrorCode::HumanRequired
    );
    assert_eq!(
        execute_p2_infra_action("dap.evaluate", &json!({}), true, false, None)
            .unwrap_err()
            .code,
        ErrorCode::ToolUnavailable
    );

    assert_eq!(
        execute_personal_comms_action("calendar.create", &json!({}), true, false, false, false)
            .unwrap_err()
            .code,
        ErrorCode::HumanRequired
    );
    assert_eq!(
        execute_personal_comms_action("calendar.create", &json!({}), true, false, true, false)
            .unwrap_err()
            .code,
        ErrorCode::ToolUnavailable
    );
    assert_eq!(
        execute_personal_comms_action("mail.search", &json!({}), true, true, false, false)
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        execute_personal_comms_action(
            "mail.send",
            &json!({"draftId":"dr-1"}),
            true,
            false,
            true,
            true
        )
        .unwrap_err()
        .code,
        ErrorCode::EffectUnknown
    );
    assert_eq!(
        execute_personal_comms_action(
            "mail.send",
            &json!({"draftId":"dr-1"}),
            true,
            false,
            true,
            false
        )
        .unwrap_err()
        .code,
        ErrorCode::ToolUnavailable
    );

    let allow: HashSet<String> = ["docs.example.com".into()].into_iter().collect();
    assert_eq!(
        validate_sandbox_browser_navigation(
            Path::new("/home/u/.config/browser"),
            Path::new("/home/u/.config/browser"),
            "https://docs.example.com/a",
            None,
            &allow
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        validate_sandbox_browser_navigation(
            Path::new("/tmp/taomni-sandbox-1"),
            Path::new("/home/u/.config/browser"),
            "https://docs.example.com/a",
            Some("https://evil.invalid/steal"),
            &allow
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );

    // Admission alone cannot authorize an authentication round. Verify
    // repeated attempts fail until a real target-bound broker exists.
    for _ in 0..2 {
        let error = execute_media_and_mfa_action(
            "mfa.authorize_authentication",
            &json!({"targetId":"ssh-prod","authRoundId":"r-1"}),
            true,
            false,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ToolUnavailable);
        assert_eq!(error.message_key, "orch.error.mfaTargetBrokerUnavailable");
        assert!(error.details.is_none());
    }
    assert_eq!(
        execute_media_and_mfa_action(
            "mfa.authorize_authentication",
            &json!({"targetId":"ssh-prod","authRoundId":"r-2"}),
            true,
            true,
        )
        .unwrap_err()
        .code,
        ErrorCode::VaultLocked
    );
    assert_eq!(
        execute_media_and_mfa_action(
            "mfa.authorize_authentication",
            &json!({"targetId":"ssh-prod","authRoundId":"r-2"}),
            false,
            false,
        )
        .unwrap_err()
        .code,
        ErrorCode::HumanRequired
    );
    assert_eq!(
        execute_media_and_mfa_action(
            "mfa.authorize_authentication",
            &json!({"targetId":"ssh-prod"}),
            true,
            false,
        )
        .unwrap_err()
        .code,
        ErrorCode::InvalidInput
    );
}

#[tokio::test]
async fn verified_resumable_download_resumes_range_verifies_sha256_and_rejects_broken_proxy() {
    use axum::{
        Router,
        http::{HeaderMap, StatusCode, header},
        routing::get,
    };
    let payload = b"taomni-local-model-artifact-payload-0123456789".to_vec();
    let expected_sha = hex::encode(Sha256::digest(&payload));
    let payload_clone = payload.clone();

    let app = Router::new().route(
        "/artifact.bin",
        get(move |headers: HeaderMap| {
            let data = payload_clone.clone();
            async move {
                if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
                    if let Some(start_s) = range
                        .strip_prefix("bytes=")
                        .and_then(|s| s.strip_suffix('-'))
                    {
                        if let Ok(start) = start_s.parse::<usize>() {
                            let slice = data[start..].to_vec();
                            let cr = format!("bytes {start}-{}/{}", data.len() - 1, data.len());
                            return (
                                StatusCode::PARTIAL_CONTENT,
                                [(header::CONTENT_RANGE, cr)],
                                slice,
                            );
                        }
                    }
                }
                (
                    StatusCode::OK,
                    [(header::CONTENT_RANGE, String::new())],
                    data,
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Artifact directories must be private regardless of the test runner's umask.
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let dir = builder.tempdir().unwrap();
    let partial = dir.path().join("model.part");
    let dest = dir.path().join("model.bin");
    std::fs::write(&partial, &payload[..12]).unwrap();
    let cancel = AtomicBool::new(false);
    let url = format!("http://127.0.0.1:{port}/artifact.bin");

    let err = verified_resumable_download(
        &url,
        &dest,
        &partial,
        &expected_sha,
        Some("http://127.0.0.1:1"),
        false,
        &cancel,
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::RuntimeUnavailable);
    assert!(!dest.exists());

    let rec =
        verified_resumable_download(&url, &dest, &partial, &expected_sha, None, true, &cancel)
            .await
            .unwrap();
    assert_eq!(rec.resumed_from_bytes, 12);
    assert!(!rec.restarted_from_zero);
    assert_eq!(rec.bytes_received, payload.len() as u64);
    assert_eq!(std::fs::read(&dest).unwrap(), payload);
    assert!(!partial.exists());

    srv.abort();
}

#[test]
fn browser_policy_never_claims_execution_or_reuses_nonempty_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let empty = parent.join("disposable");
    let personal = parent.join("personal");
    std::fs::create_dir(&personal).unwrap();
    let allow = HashSet::from(["docs.example.com".to_string()]);
    let result = validate_sandbox_browser_navigation(
        &empty,
        &personal,
        "https://docs.example.com/a",
        None,
        &allow,
    )
    .unwrap();
    assert_eq!(
        result,
        json!({"policyOnly":true,"allowedHost":"docs.example.com"})
    );
    assert!(!empty.exists());
    for raw in [
        "file://docs.example.com/a",
        "https://person@docs.example.com/a",
        "http://docs.example.com/a",
        "https://docs.example.com:8443/a",
        "https://docs.example.com./a",
    ] {
        assert!(validate_sandbox_browser_navigation(&empty, &personal, raw, None, &allow).is_err());
    }
    assert!(
        validate_sandbox_browser_navigation(
            &parent,
            &personal,
            "https://docs.example.com/a",
            None,
            &allow
        )
        .is_err()
    );
    std::fs::create_dir(&empty).unwrap();
    std::fs::write(empty.join("existing-session"), b"test marker").unwrap();
    assert!(
        validate_sandbox_browser_navigation(
            &empty,
            &personal,
            "https://docs.example.com/a",
            None,
            &allow
        )
        .is_err()
    );
}

#[test]
fn media_admission_never_claims_capture_or_local_engine_without_person() {
    let local = json!({"egressPolicy":"local_llm_only"});
    for action in ["ocr.recognize", "voice.transcribe"] {
        assert_eq!(
            execute_media_and_mfa_action(action, &local, false, false)
                .unwrap_err()
                .code,
            ErrorCode::HumanRequired
        );
        assert_eq!(
            execute_media_and_mfa_action(action, &local, true, false)
                .unwrap_err()
                .code,
            ErrorCode::ToolUnavailable
        );
        assert_eq!(
            execute_media_and_mfa_action(
                action,
                &json!({"egressPolicy":"allow_cloud_llm","cloudOptIn":false}),
                true,
                false
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
    }
    for bad in [
        json!({"selectedWindowId":""}),
        json!({"selectedRegion":null}),
        json!({"selectedRegion":{"x":1,"y":1,"width":0,"height":10}}),
    ] {
        assert_eq!(
            execute_media_and_mfa_action("capture.screenshot", &bad, true, false)
                .unwrap_err()
                .code,
            ErrorCode::HumanRequired
        );
    }
    let candidate = json!({"selectedRegion":{"x":1,"y":1,"width":10,"height":10}});
    assert_eq!(
        execute_media_and_mfa_action("capture.screenshot", &candidate, false, false)
            .unwrap_err()
            .code,
        ErrorCode::HumanRequired
    );
    assert_eq!(
        execute_media_and_mfa_action("capture.screenshot", &candidate, true, false)
            .unwrap_err()
            .code,
        ErrorCode::ToolUnavailable
    );
    assert_eq!(
        execute_media_and_mfa_action("capture.screenshot", &candidate, true, true)
            .unwrap_err()
            .code,
        ErrorCode::VaultLocked
    );
}
