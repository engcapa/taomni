#![cfg(windows)]
//! Each review and approval is a new hosted Windows process against a
//! private synthetic profile. Keep the original committed cases intact.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

fn request(
    matching: bool,
    root: &Path,
    selection: Option<(&str, &str)>,
    flags: &[&str],
    token: Option<&str>,
    status: i32,
) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cmd.args(["orchestration", "profile-privacy"]);
    if let Some((id, ordinal)) = selection {
        cmd.args(["--agent-replaced-member", id, "--ordinal", ordinal]);
    } else {
        cmd.arg(if matching {
            "--agent-uncommitted-members"
        } else {
            "--agent-replaced-members"
        });
    }
    cmd.args(flags).arg("--profile-dir").arg(root);
    if let Some(token) = token {
        cmd.args(["--confirm-review", token]);
    }
    let out = cmd.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["ok"], status == 0);
    for sensitive in [
        EPOCH,
        "generation",
        "S-1-",
        "taomni.db",
        "notes.db",
        "vault.db",
        JOURNAL,
        INTENT,
        "saved_sha256",
        "original bytes",
        "staged bytes",
        "writer.lock",
        "backups",
        "taomni-ordinal-",
    ] {
        assert!(!response.to_string().contains(sensitive));
    }
    if status == 0 {
        assert_eq!(response["committed"], false);
        assert_eq!(response["restoreAuthorized"], false);
        assert_eq!(response["activeMatchesSaved"], matching);
        if !matching {
            assert_eq!(response["forwardPrefixMatched"], true);
        }
        assert_eq!(response["current"]["id"], ID);
    } else {
        assert!(response.get("current").is_none() && response.get("review").is_none());
    }
    response
}

#[test]
#[ignore = "Hosted Windows CLI, interrupted uncommitted replacement, independent owner process and NTFS evidence"]
fn windows_cli_replaced_member_requires_unique_forward_evidence_and_does_not_resume_the_restore() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &temp.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let preview = |status| request(false, root, None, &[], None, status);
    let change = |ordinal: &str, flags: &[&str], review: &str, status| {
        request(
            false,
            root,
            Some((ID, ordinal)),
            flags,
            Some(review),
            status,
        )
    };
    let committed = invoke(root, None, &[], None, 0);
    preview(3);
    let control = root.join(JOURNAL);
    let mut journal: Value = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    journal["committed"] = json!(false);
    write_private_atomic(&control, journal.to_string().as_bytes(), true).unwrap();
    let primary = root.join(DB);
    let wal = root.join("orchestration.db-wal");
    write_private_atomic(&primary, b"original bytes", true).unwrap();
    write_private_atomic(&wal, b"original bytes", false).unwrap();
    let matched = request(true, root, None, &[], None, 0);
    preview(3);
    write_private_atomic(&primary, b"staged bytes", true).unwrap();
    request(true, root, None, &[], None, 3);
    let initial = preview(0);
    let view = &initial["current"];
    assert_eq!(view["families"], 1);
    assert_eq!(view["replacedPrimaries"], 1);
    assert_eq!(view["removedSidecars"], 0);
    assert_eq!(view["replacedOrder"], json!(["agent"]));
    assert_eq!(view["waitingOrder"], json!([]));
    assert_eq!(view["retainedRoles"], json!(["agent:wal"]));
    assert_eq!(view["absentRoles"], json!(["agent:shm", "agent:journal"]));
    assert_eq!(view["removedRoles"], json!([]));
    let first = view["members"][0]["review"].as_str().unwrap();
    let mut flags = [
        "--replaced-primaries",
        "1",
        "--removed-sidecars",
        "0",
        "--verified-original-journal",
        "--verified-manifest-order",
        "--verified-replacement-set",
        "--verified-read-only-history",
    ];
    for prior in [&matched, &committed] {
        change(
            "0",
            &flags,
            prior["current"]["members"][0]["review"].as_str().unwrap(),
            4,
        );
    }
    for i in 4..8 {
        let mut missing = flags.to_vec();
        missing.remove(i);
        change("0", &missing, first, 2);
    }
    change("3", &flags, first, 4);
    flags[3] = "1";
    change("0", &flags, first, 4);
    fs::remove_file(&wal).unwrap();
    change("0", &flags, first, 4);
    let revised = preview(0);
    assert_eq!(revised["current"]["removedRoles"], json!(["agent:wal"]));
    assert_eq!(revised["current"]["removedSidecars"], 1);
    let ticket = revised["current"]["members"][0]["review"].as_str().unwrap();
    write_private_atomic(&primary, b"staged bytes", true).unwrap();
    change("0", &flags, ticket, 4);
    let fresh = preview(0);
    let a = fresh["current"]["members"][0]["review"].as_str().unwrap();
    let b = fresh["current"]["members"][1]["review"].as_str().unwrap();
    let paths = [
        primary,
        control,
        root.join(INTENT),
        root.join(".profile-state.json"),
        saved.join("0"),
        saved.join("3"),
        root.join(".pending_restore/databases").join(DB),
    ];
    let snapshot = || paths.each_ref().map(|p| fs::read(p).unwrap());
    let before = snapshot();
    let done = change("0", &flags, a, 0);
    assert_eq!(done["ordinal"], 0);
    for field in [
        "verifiedOriginalJournal",
        "verifiedManifestOrder",
        "verifiedReplacementSet",
        "verifiedReadOnlyHistory",
        "applied",
    ] {
        assert_eq!(done[field], true, "{field}");
    }
    for field in [
        "activeChanged",
        "rotationChanged",
        "journalChanged",
        "restoreAuthorized",
    ] {
        assert_eq!(done[field], false, "{field}");
    }
    assert_eq!(done["current"]["remainingChanges"], 1);
    assert!(done["current"]["members"][1]["review"].is_null());
    assert!(read_private(&saved.join("0"), 64).is_ok());
    assert!(read_private(&saved.join("3"), 64).is_err());
    change("0", &flags, a, 4);
    change("3", &flags, b, 4);
    let final_plan = preview(0);
    let next = final_plan["current"]["members"][1]["review"]
        .as_str()
        .unwrap();
    assert_eq!(
        change("3", &flags, next, 0)["current"]["remainingChanges"],
        0
    );
    assert_eq!(preview(0)["current"]["remainingChanges"], 0);
    assert_eq!(snapshot(), before);
    assert!(!wal.exists() && !saved.join("previous-agent").exists());
}
