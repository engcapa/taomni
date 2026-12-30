//! Single direct three-database cleanup in a disposable Windows profile.
//! Each call below starts the exact CLI built with this fixture.
use super::*;
use taomni_profile_locks::windows_private_files::write_private_atomic;

fn closed(profile: &Path) -> ([String; 3], String) {
    let (prepared, body, _) = establish(profile);
    let (id, stage, direct) = prepared.finish_direct(profile, &body).unwrap();
    assert_eq!(id, ID);
    let commit = hex::encode(Sha256::digest(body));
    let stage = hex::encode(stage);
    for (kind, value) in [("commit", &commit), ("stage", &stage)] {
        let path = profile.join(format!("backups/agent-{kind}-{ID}.sha256"));
        write_private_atomic(&path, format!("{value}\n").as_bytes(), false).unwrap();
    }
    fs::remove_file(profile.join(INTENT)).unwrap();
    let mut observed = Vec::new();
    let (result, cleanup) = direct
        .unwrap()
        .finish_recorded(|item, step, digest| {
            assert_eq!(item, ID);
            assert_eq!(step, observed.len() + 1);
            observed.push(hex::encode(digest));
            Ok(())
        })
        .unwrap();
    assert_eq!(result, ID);
    assert_eq!(observed.len(), 2);
    assert!(!profile.join(".pending_restore").exists());
    assert!(!observed.contains(&hex::encode(cleanup)));
    (
        [commit, stage, hex::encode(cleanup)],
        observed.pop().unwrap(),
    )
}

fn execute(root: &Path, keys: &[String; 3], apply: Option<&str>, expected: i32) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args([
        "orchestration",
        "profile-privacy",
        if apply.is_some() {
            "--protect-closed-copy"
        } else {
            "--closed-copies"
        },
        ID,
        "--staged-files",
        "3",
        "--commit-sha256",
        &keys[0],
        "--stage-sha256",
        &keys[1],
        "--cleanup-sha256",
        &keys[2],
        "--verified-independent-record",
    ]);
    if apply.is_some() {
        cli.args([
            "--verified-cleanup-complete",
            "--family",
            "rolling",
            "--agent-file",
            DB,
            "--bytes",
            &ORIGINAL.len().to_string(),
            "--verified-both-families",
            "--verified-all-members",
            FLAGS[0],
            FLAGS[1],
        ]);
    }
    cli.arg("--profile-dir").arg(root);
    if let Some(review) = apply {
        cli.args(["--confirm-review", review]);
    }
    let out = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(expected));
    assert!(out.stderr.is_empty());
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    let raw = response.to_string();
    for value in keys
        .iter()
        .map(String::as_str)
        .chain([
            INTENT,
            JOURNAL,
            EPOCH,
            "S-1-",
            "backups",
            "original bytes",
            "staged bytes",
        ])
        .chain(apply)
    {
        assert!(!raw.contains(value));
    }
    assert_eq!(response["ok"], expected == 0);
    if expected != 0 {
        assert!(response.get("current").is_none());
        return response;
    }
    assert_eq!(response["scope"], "closed-copy");
    for key in [
        "cleanupMatched",
        "stagingAbsent",
        "intentAbsent",
        "commitMatched",
        "stageMatched",
        "originalsMatched",
        "activeMatched",
        "independentRecordAttested",
    ] {
        assert_eq!(response[key], true);
    }
    for key in [
        "restoreAuthorized",
        "stagedChanged",
        "numberedChanged",
        "tailMatched",
        "filesMoved",
        "filesRemoved",
    ] {
        assert_eq!(response[key], false);
    }
    for key in [
        "applied",
        "cleanupAttested",
        "familiesAttested",
        "membersAttested",
        "readOnlyHistoryAttested",
    ] {
        assert_eq!(response[key], apply.is_some());
    }
    let view = &response["current"];
    assert_eq!(view["id"], ID);
    assert_eq!(view["cleared"], 3);
    assert_eq!(view["staged"], json!([]));
    assert_eq!(view["stagedFiles"], 3);
    assert_eq!(view["copies"].as_array().unwrap().len(), 1);
    assert_eq!(view["copies"][0]["family"], "rolling");
    assert_eq!(view["copies"][0]["name"], DB);
    response
}

fn disposable_root() -> Disposable {
    let tmp =
        Disposable(std::env::temp_dir().join(format!("taomni-closed-{}", uuid::Uuid::new_v4())));
    create_sqlite_directory(&tmp.0).unwrap();
    tmp
}

#[test]
#[ignore = "Hosted Windows only with a verified completed direct restore and original CLI"]
fn windows_cli_cleaned_copies_accept_one_complete_receipt_and_refuse_its_replay() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let tmp = disposable_root();
    let profile = tmp.0.join("profile");
    create_sqlite_directory(&profile).unwrap();
    let (keys, prefix) = closed(&profile);
    let control = fs::read(profile.join(JOURNAL)).unwrap();
    let file = profile.join("backups/pre_restore_safety_copy").join(DB);
    share(&file, "*S-1-1-0:R");
    let mut wrong = keys.clone();
    wrong[2] = prefix;
    execute(&profile, &wrong, None, 3);
    let preview = execute(&profile, &keys, None, 0);
    assert_eq!(preview["current"]["remainingCopyChanges"], 1);
    let token = preview["current"]["copies"][0]["review"].as_str().unwrap();
    execute(&profile, &keys, Some(&"5".repeat(64)), 4);
    let result = execute(&profile, &keys, Some(token), 0);
    assert_eq!(result["current"]["remainingCopyChanges"], 0);
    assert!(result["current"]["copies"][0].get("review").is_none());
    execute(&profile, &keys, Some(token), 4);
    assert_eq!(fs::read(profile.join(JOURNAL)).unwrap(), control);
    assert_eq!(read_private(&file, 128).unwrap(), ORIGINAL);
    assert!(!profile.join(INTENT).exists());
    assert!(!profile.join(".pending_restore").exists());
}

#[test]
#[ignore = "Hosted Windows only with a new object at the same name after approval"]
fn windows_cli_cleaned_copies_reject_identical_replacements_across_processes() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let tmp = disposable_root();
    let profile = tmp.0.join("profile");
    create_sqlite_directory(&profile).unwrap();
    let (keys, _) = closed(&profile);
    let file = profile.join("backups/pre_restore_safety_copy").join(DB);
    share(&file, "*S-1-1-0:R");
    let first = execute(&profile, &keys, None, 0);
    let prior = first["current"]["copies"][0]["review"].as_str().unwrap();
    fs::rename(&file, tmp.0.join("held")).unwrap();
    write_private_atomic(&file, ORIGINAL, false).unwrap();
    share(&file, "*S-1-1-0:R");
    execute(&profile, &keys, Some(prior), 3);
    assert!(read_private(&file, 128).is_err());
    assert_eq!(fs::read(&file).unwrap(), ORIGINAL);
}
