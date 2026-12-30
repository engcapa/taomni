#![cfg(windows)]
//! The caller can act only on one role. Every other read-shared role
//! must stay observable until a subsequent fresh decision is supplied.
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

struct Records {
    commit: String,
    stage: String,
    tail: Option<String>,
}

fn run(
    root: &Path,
    records: &Records,
    target: &str,
    approval: Option<(&str, &str, &str)>,
    code: i32,
) -> Value {
    let partial = records.tail.is_some();
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args([
        "orchestration",
        "profile-privacy",
        if approval.is_some() {
            "--protect-staged-group"
        } else {
            "--staged-group"
        },
        target,
        ID,
        "--staged-files",
        "3",
        "--cleared",
        if partial { "1" } else { "0" },
    ]);
    if let Some((sizes, shared, _)) = approval {
        cli.args([
            "--sizes",
            sizes,
            "--read-shared",
            shared,
            "--numbered-files",
            "3",
            "--previous-files",
            "0",
            "--verified-all-members",
            FLAGS[0],
            FLAGS[1],
        ]);
    }
    cli.args([
        "--commit-sha256",
        &records.commit,
        "--stage-sha256",
        &records.stage,
    ]);
    if let Some(tail) = &records.tail {
        cli.args(["--tail-sha256", tail]);
    }
    cli.args(["--verified-independent-record", "--profile-dir"])
        .arg(root);
    if let Some((_, _, token)) = approval {
        cli.args(["--confirm-review", token]);
    }
    let out = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(code));
    assert!(out.stderr.is_empty());
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["ok"], code == 0);
    let text = response.to_string();
    for hidden in [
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
        &records.commit,
        &records.stage,
    ] {
        assert!(!text.contains(hidden));
    }
    if let Some(tail) = &records.tail {
        assert!(!text.contains(tail));
    }
    if code != 0 {
        for hidden in [DB, SESSIONS, NOTES, ID] {
            assert!(!text.contains(hidden));
        }
        assert!(response.get("current").is_none() && response.get("review").is_none());
        return response;
    }
    assert_eq!(response["scope"], "staged-group");
    for flag in [
        "committed",
        "intentAbsent",
        "commitMatched",
        "stageMatched",
        "activeMatched",
        "originalsMatched",
        "independentRecordAttested",
    ] {
        assert_eq!(response[flag], true);
    }
    for flag in ["applied", "readOnlyHistoryAttested", "membersAttested"] {
        assert_eq!(response[flag], approval.is_some());
    }
    for flag in ["restoreAuthorized", "filesMoved", "filesRemoved"] {
        assert_eq!(response[flag], false);
    }
    assert_eq!(response["stagingComplete"], !partial);
    assert_eq!(response["tailMatched"], partial);
    let row = &response["current"];
    assert_eq!(row["id"], ID);
    assert_eq!(row["target"], target);
    assert_eq!(row["stagedFiles"], 3);
    assert_eq!(row["numberedFiles"], 3);
    assert_eq!(row["previousFiles"], 0);
    assert_eq!(row["cleared"], usize::from(partial));
    assert_eq!(row["sizes"], if partial { "12,12" } else { "12,12,12" });
    assert_eq!(row["change"], row.get("review").is_some());
    let shared: Vec<_> = row["readShared"].as_str().unwrap().split(',').collect();
    let names = &[NOTES, DB, SESSIONS][usize::from(partial)..];
    let members: Vec<_> = names
        .iter()
        .map(|name| json!({"name":name,"bytes":CONTENT.len(),"sharedRead":shared.contains(name)}))
        .collect();
    assert_eq!(row["members"], json!(members));
    assert_eq!(row["change"], shared.contains(&target));
    row.clone()
}

fn check(partial: bool) {
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let (records, saved) = if partial {
        let ([commit, stage, tail], saved) = start(root, 1);
        (
            Records {
                commit,
                stage,
                tail: Some(tail),
            },
            saved,
        )
    } else {
        let (prepared, raw, saved) = establish(root);
        let (id, proof) = prepared.finish(root, &raw).unwrap();
        assert_eq!(id, ID);
        fs::remove_file(root.join(INTENT)).unwrap();
        (
            Records {
                commit: hex::encode(Sha256::digest(&raw)),
                stage: hex::encode(proof),
                tail: None,
            },
            saved,
        )
    };
    let dir = root.join(STAGED);
    let names = &[NOTES, DB, SESSIONS][usize::from(partial)..];
    let sizes = if partial { "12,12" } else { "12,12,12" };
    let all = names.join(",");
    let mut stable = vec![
        saved.join("0"),
        saved.join("4"),
        saved.join("8"),
        root.join(DB),
        root.join(SESSIONS),
        root.join(NOTES),
        root.join(JOURNAL),
        root.join(".profile-state.json"),
    ];
    let rolling = root.join("backups/pre_restore_safety_copy");
    for name in [NOTES, DB, SESSIONS] {
        stable.push(rolling.join(name));
    }
    for name in names {
        let target = dir.join(name);
        stable.push(target.clone());
        assert_eq!(read_private(&target, 64).unwrap(), CONTENT);
        share(&target, "*S-1-1-0:R");
    }
    let read = || {
        stable
            .iter()
            .map(|path| fs::read(path).unwrap())
            .collect::<Vec<_>>()
    };
    let initial = read();
    let before = run(root, &records, DB, None, 0);
    assert_eq!(before["readShared"], all);
    let token = before["review"].as_str().unwrap();
    assert_eq!(token.len(), 64);
    run(root, &records, SESSIONS, Some((sizes, &all, token)), 4);
    run(root, &records, DB, Some((sizes, DB, token)), 4);
    run(
        root,
        &records,
        DB,
        Some(("13,12", &all, token)),
        if partial { 4 } else { 2 },
    );
    run(root, &records, DB, Some((sizes, &all, &records.stage)), 2);
    run(root, &records, "taomni.db-shm", None, 2);
    if partial {
        run(root, &records, NOTES, None, 2);
        let full = Records {
            commit: records.commit.clone(),
            stage: records.stage.clone(),
            tail: None,
        };
        run(root, &full, DB, None, 3);
    }
    let held = fs::File::open(dir.join(SESSIONS)).unwrap();
    run(root, &records, DB, Some((sizes, &all, token)), 3);
    drop(held);
    share(&dir.join(SESSIONS), "*S-1-5-32-545:R");
    run(root, &records, DB, Some((sizes, &all, token)), 4);
    assert_eq!(read(), initial);
    let peer = run(root, &records, SESSIONS, None, 0);
    for (index, name) in names.iter().enumerate() {
        let review = run(root, &records, name, None, 0);
        let shared = names[index..].join(",");
        assert_eq!(review["readShared"], shared);
        let key = review["review"].as_str().unwrap();
        assert_ne!(key, token);
        if *name == SESSIONS {
            run(
                root,
                &records,
                name,
                Some((sizes, &shared, peer["review"].as_str().unwrap())),
                4,
            );
        }
        let next = run(root, &records, name, Some((sizes, &shared, key)), 0);
        assert_eq!(next["readShared"], names[index + 1..].join(","));
        assert_eq!(next["change"], false);
        assert_eq!(run(root, &records, name, None, 0), next);
        run(root, &records, name, Some((sizes, &shared, key)), 4);
        for (i, member) in names.iter().enumerate() {
            let result = read_private(&dir.join(member), 64);
            if i <= index {
                assert_eq!(result.unwrap(), CONTENT);
            } else {
                assert!(result.is_err());
            }
        }
        assert_eq!(read(), initial);
        assert_eq!(dir.join(NOTES).exists(), !partial);
        assert!(!root.join(INTENT).exists());
    }
}

#[test]
#[ignore = "Isolated hosted Windows process and disposable NTFS profile only"]
fn windows_cli_pending_group_binds_all_three_primaries_then_protects_one_at_a_time() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    check(false);
}

#[test]
#[ignore = "Isolated hosted Windows direct cleanup interruption with separate CLI processes"]
fn windows_cli_pending_group_needs_a_distinct_independent_proof_for_the_two_remaining_primaries() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    check(true);
}
