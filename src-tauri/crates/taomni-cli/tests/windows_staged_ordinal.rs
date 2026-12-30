#![cfg(windows)]
//! Out-of-process recheck of independent authority while full or partial
//! staging and one numeric backup file are both shared for reading.
#[path = "common/journal_case.rs"]
mod fixture;
#[path = "common/pending_three.rs"]
mod pending_three;
use fixture::*;
use pending_three::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{create_sqlite_directory, read_private};

fn request(
    copies: bool,
    root: &Path,
    keys: &[String; 3],
    cleared: usize,
    apply: Option<(&str, &str, &str)>,
    code: i32,
) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args([
        "orchestration",
        "profile-privacy",
        match (copies, apply.is_some()) {
            (true, true) => "--protect-staged-copy",
            (true, false) => "--staged-copies",
            (false, true) => "--protect-staged-ordinal",
            (false, false) => "--staged-ordinals",
        },
        ID,
        "--staged-files",
        "3",
        "--cleared",
        &cleared.to_string(),
        "--commit-sha256",
        &keys[0],
        "--stage-sha256",
        &keys[1],
    ]);
    if cleared != 0 {
        cli.args(["--tail-sha256", &keys[2]]);
    }
    cli.arg("--verified-independent-record");
    if let Some((number, size, _)) = apply {
        cli.args([
            if copies { "--family" } else { "--ordinal" },
            number,
            "--agent-file",
            DB,
            "--bytes",
            size,
        ]);
        if copies {
            cli.arg("--verified-both-families");
        }
        cli.args(["--verified-all-members", FLAGS[0], FLAGS[1]]);
    }
    cli.arg("--profile-dir").arg(root);
    if let Some((_, _, token)) = apply {
        cli.args(["--confirm-review", token]);
    }
    let out = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(code));
    assert!(out.stderr.is_empty());
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = answer.to_string();
    assert_eq!(answer["ok"], code == 0);
    for value in [
        "taomni-ordinal-",
        "S-1-",
        "backups",
        EPOCH,
        INTENT,
        JOURNAL,
        "original bytes",
        "staged bytes",
        "generation",
        "writer.lock",
        &keys[0],
        &keys[1],
        &keys[2],
    ] {
        assert!(!text.contains(value));
    }
    if let Some((_, _, token)) = apply {
        assert!(!text.contains(token));
    }
    if code != 0 {
        assert!(answer.get("current").is_none());
        return answer;
    }
    for key in [
        "restoreAuthorized",
        "stagedChanged",
        "filesMoved",
        "filesRemoved",
    ] {
        assert_eq!(answer[key], false);
    }
    for key in [
        "intentAbsent",
        "committed",
        "commitMatched",
        "stageMatched",
        "independentRecordAttested",
        "activeMatched",
        "originalsMatched",
    ] {
        assert_eq!(answer[key], true);
    }
    assert_eq!(
        answer["scope"],
        if copies {
            "staged-copy"
        } else {
            "staged-ordinal"
        }
    );
    if copies {
        assert_eq!(answer["numberedChanged"], false);
        assert_eq!(answer["familiesAttested"], apply.is_some());
    }
    assert_eq!(answer["tailMatched"], cleared > 0);
    for key in ["applied", "membersAttested", "readOnlyHistoryAttested"] {
        assert_eq!(answer[key], apply.is_some());
    }
    let row = &answer["current"];
    assert_eq!(row["stagedFiles"], 3);
    assert_eq!(row["cleared"], cleared);
    assert_eq!(row["id"], ID);
    if !copies {
        assert_eq!(row["previousFiles"], 0);
    }
    assert_eq!(row["guardedFiles"], 2);
    let names = remaining(cleared);
    assert_eq!(
        row["staged"],
        json!(
            names
                .iter()
                .map(|v| json!({
                    "name":v,"bytes":CONTENT.len().to_string(),"readShared":true
                }))
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(row["members"].as_array().unwrap().len(), 1);
    let member = &row["members"][0];
    assert_eq!(member["ordinal"], 4);
    assert_eq!(member["name"], DB);
    assert_eq!(member["bytes"], ORIGINAL.len().to_string());
    assert_eq!(
        row["remainingChanges"],
        usize::from(member["change"] == true)
    );
    if copies {
        assert_eq!(member["change"], true);
        assert!(member["review"].is_null());
        let entries = row["copies"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        let copy = &entries[0];
        assert_eq!(copy["family"], "rolling");
        assert_eq!(copy["name"], DB);
        assert_eq!(copy["bytes"], ORIGINAL.len().to_string());
        assert!(copy["readShared"].is_boolean());
        assert_eq!(
            row["remainingCopyChanges"],
            usize::from(copy["readShared"] == true)
        );
        return copy.clone();
    }
    member.clone()
}

fn call(
    root: &Path,
    keys: &[String; 3],
    cleared: usize,
    apply: Option<(&str, &str, &str)>,
    code: i32,
) -> Value {
    request(false, root, keys, cleared, apply, code)
}

fn remaining(n: usize) -> &'static [&'static str] {
    match n {
        0 => &[NOTES, DB, SESSIONS],
        1 => &[DB, SESSIONS],
        2 => &[DB],
        _ => panic!("invalid prefix"),
    }
}

fn check(cleared: usize) {
    verify(cleared, false)
}

fn verify(cleared: usize, copies: bool) {
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let (keys, saved) = if cleared > 0 {
        start(root, cleared)
    } else {
        let (prepared, raw, saved) = establish(root);
        let (id, proof) = prepared.finish(root, &raw).unwrap();
        assert_eq!(id, ID);
        fs::remove_file(root.join(INTENT)).unwrap();
        (
            [
                hex::encode(Sha256::digest(&raw)),
                hex::encode(proof),
                "unused".into(),
            ],
            saved,
        )
    };
    let selected = saved.join("4");
    let dir = root.join(STAGED);
    let mut files = vec![
        saved.join("0"),
        selected.clone(),
        saved.join("8"),
        root.join(JOURNAL),
        root.join(NOTES),
        root.join(DB),
        root.join(SESSIONS),
        root.join("backups/pre_restore_safety_copy").join(DB),
    ];
    share(&selected, "*S-1-1-0:R");
    for name in remaining(cleared) {
        let file = dir.join(name);
        share(&file, "*S-1-1-0:R");
        files.push(file);
    }
    let snapshot = || {
        files
            .iter()
            .map(|path| Sha256::digest(fs::read(path).unwrap()))
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    if copies {
        let rolling = root.join("backups/pre_restore_safety_copy").join(DB);
        share(&rolling, "*S-1-1-0:R");
        call(root, &keys, cleared, None, 3);
        let first = request(true, root, &keys, cleared, None, 0);
        assert_eq!(first["readShared"], true);
        let token = first["review"].as_str().unwrap();
        assert_eq!(token.len(), 64);
        let apply = |family, bytes, proof, code| {
            request(
                true,
                root,
                &keys,
                cleared,
                Some((family, bytes, proof)),
                code,
            )
        };
        apply("4", "14", token, 2);
        apply("previous", "14", token, 4);
        apply("rolling", "13", token, 4);
        if cleared > 0 {
            request(true, root, &keys, 0, None, 3);
        }
        for i in 0..if cleared == 0 { 2 } else { 3 } {
            let mut wrong = keys.clone();
            wrong[i] = "5".repeat(64);
            request(true, root, &wrong, cleared, None, 3);
        }
        share(&dir.join(DB), "*S-1-5-32-545:R");
        apply("rolling", "14", token, 4);
        let reread = request(true, root, &keys, cleared, None, 0);
        let fresh = reread["review"].as_str().unwrap();
        assert_ne!(token, fresh);
        let done = apply("rolling", "14", fresh, 0);
        assert_eq!(done["readShared"], false);
        assert!(done.get("review").is_none());
        apply("rolling", "14", fresh, 4);
        assert_eq!(request(true, root, &keys, cleared, None, 0), done);
        assert_eq!(read_private(&rolling, 64).unwrap(), ORIGINAL);
        assert!(read_private(&selected, 64).is_err());
        assert!(read_private(&dir.join(DB), 64).is_err());
        assert_eq!(snapshot(), before);
        call(root, &keys, cleared, Some(("4", "14", fresh)), 4);
        assert_eq!(call(root, &keys, cleared, None, 0)["change"], true);
        return;
    }
    let first = call(root, &keys, cleared, None, 0);
    let proof = first["review"].as_str().unwrap();
    assert_eq!(proof.len(), 64);
    assert_eq!(first["change"], true);
    let apply = |n, size, token, code| call(root, &keys, cleared, Some((n, size, token)), code);
    apply("0", "14", proof, 2);
    apply("4", "13", proof, 4);
    for i in 0..if cleared == 0 { 2 } else { 3 } {
        let mut wrong = keys.clone();
        wrong[i] = "5".repeat(64);
        call(root, &wrong, cleared, None, 3);
        call(root, &wrong, cleared, Some(("4", "14", proof)), 3);
    }
    if cleared != 0 {
        call(root, &keys, 0, None, 3);
    }
    share(&dir.join(DB), "*S-1-5-32-545:R");
    apply("4", "14", proof, 4);
    assert!(read_private(&selected, 64).is_err());
    let reread = call(root, &keys, cleared, None, 0);
    let fresh = reread["review"].as_str().unwrap();
    assert_ne!(fresh, proof);
    let done = apply("4", "14", fresh, 0);
    assert_eq!(done["change"], false);
    assert!(done["review"].is_null());
    assert_eq!(call(root, &keys, cleared, None, 0), done);
    apply("4", "14", fresh, 4);
    assert_eq!(read_private(&selected, 64).unwrap(), ORIGINAL);
    for name in remaining(cleared) {
        assert!(read_private(&dir.join(name), 64).is_err());
    }
    assert_eq!(snapshot(), before);
    assert!(!root.join(INTENT).exists());
}

#[test]
#[ignore = "Hosted Windows only. Real process and untouched full staged set"]
fn windows_cli_pending_ordinal_requires_a_fresh_independent_review_without_changing_staging() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    check(0);
}

#[test]
#[ignore = "Hosted Windows only. Distinct interrupted cleanup steps with actual NTFS ACLs"]
fn windows_cli_pending_ordinal_rechecks_the_exact_receipt_after_each_authorized_prefix() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    check(1);
    check(2);
}

#[test]
#[ignore = "Hosted Windows only. Match the rolling copy and refuse cross-family and ordinal review reuse"]
fn windows_cli_pending_copies_protect_only_one_exact_published_agent_role() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    verify(0, true);
}

#[test]
#[ignore = "Hosted Windows only. Each partial staging set requires its original receipt"]
fn windows_cli_pending_copies_require_the_original_prefix_proof_and_current_snapshot() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    verify(1, true);
    verify(2, true);
}

#[path = "common/closed_copies.rs"]
mod cleaned;
