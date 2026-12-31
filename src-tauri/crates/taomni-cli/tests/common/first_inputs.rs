//! Actual CLI in a disposable profile, never run on the developer host.
use super::*;

#[test]
#[ignore = "Hosted Windows NTFS: real first-input CLI, independent empty slots and a stale sibling review"]
fn windows_cli_first_input_needs_explicit_original_absence_and_a_fresh_per_role_consent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-inputs-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let staged = &root.join(".pending_restore/databases").join(DB);
    let active = &root.join(DB);
    let wal = &root.join("orchestration.db-wal");
    let rolling = root.join("backups/pre_restore_safety_copy");
    write_private_atomic(active, b"staged bytes", true).unwrap();
    write_private_atomic(wal, b"original bytes", false).unwrap();
    let control = root.join(JOURNAL);
    let mut journal: Value = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert_eq!(
        journal["agent_copies"]["previous"],
        json!([null, null, null, null])
    );
    journal["committed"] = json!(false);
    write_private_atomic(&control, journal.to_string().as_bytes(), true).unwrap();
    for path in [active, staged] {
        expose(path);
    }
    let snapshot = || {
        [
            control.clone(),
            root.join(INTENT),
            active.to_owned(),
            wal.to_owned(),
            staged.to_owned(),
            saved.join("0"),
            saved.join("3"),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let original = snapshot();
    let preview = |command, code| call(root, &[command, "--input-state", "replacing"], None, code);
    let protect = |source, token: &str, expected| {
        call(
            root,
            &[
                "--agent-protect-first-input",
                "--input-state",
                "replacing",
                ID,
                "--active-agent-files",
                "2",
                "--staged-files",
                "1",
                "--rolling-files",
                "0",
                "--numbered-files",
                "2",
                "--replaced-primaries",
                "1",
                "--removed-sidecars",
                "0",
                "--verified-original-intent",
                "--verified-no-prior-agent-copy",
                "--source",
                source,
                "--agent-file",
                DB,
                "--bytes",
                "12",
                "--verified-uncommitted-inputs",
                "--verified-all-members",
                FLAGS[0],
                FLAGS[1],
            ],
            Some(token),
            expected,
        )
    };
    const FIRST: &str = "--agent-first-inputs";
    const OLD: &str = "--agent-uncommitted-inputs";
    preview(OLD, 3);
    let first = preview(FIRST, 0);
    assert_eq!(first["scope"], "first-restore-input");
    assert_eq!(first["originalRollingAgentSlotsEmpty"], true);
    assert_eq!(first["noPriorAgentCopyAttested"], false);
    assert_eq!(first["current"]["rolling"], json!([]));
    assert_eq!(first["current"]["rollingFiles"], 0);
    assert_eq!(first["current"]["remainingInputChanges"], 2);
    let inputs = &first["current"]["inputs"];
    let active_token = inputs[0]["review"].as_str().unwrap();
    let staged_token = inputs[2]["review"].as_str().unwrap();
    assert_ne!(active_token, staged_token);
    protect("staged", active_token, 4);
    let after = protect("staged", staged_token, 0);
    assert_eq!(after["applied"], true);
    assert_eq!(after["noPriorAgentCopyAttested"], true);
    assert_eq!(after["current"]["inputs"][2]["readShared"], false);
    assert_eq!(after["current"]["inputs"][0]["readShared"], true);
    assert_eq!(
        read_private(staged, 128).unwrap().as_slice(),
        b"staged bytes"
    );
    protect("active", active_token, 4);
    let next = preview(FIRST, 0);
    let fresh = next["current"]["inputs"][0]["review"].as_str().unwrap();
    assert_ne!(active_token, fresh);
    let final_report = protect("active", fresh, 0);
    assert_eq!(final_report["current"]["remainingInputChanges"], 0);
    assert_eq!(snapshot(), original);
    assert!(fs::read_dir(&rolling).unwrap().next().is_none());
    preview(OLD, 3);
    // An originally recorded but missing primary cannot be reclassified.
    journal["agent_copies"]["previous"][0] = json!(hex::encode(Sha256::digest(b"lost")));
    write_private_atomic(&control, journal.to_string().as_bytes(), true).unwrap();
    preview(FIRST, 3);
    preview(OLD, 3);
}
