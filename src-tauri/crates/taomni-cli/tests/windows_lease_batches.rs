#![cfg(windows)]
//! Hosted only. Exercise the packaged command shape without any profile
//! discovery, user-owned directory, real credential or live database.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_private_directory, create_sqlite_directory, read_private, verify_private_directory,
    write_private_atomic,
};

struct Profile(PathBuf);
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command(profile: &Path, batch: bool, confirm: Option<&str>, exit: i32) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args(["orchestration", "profile-privacy", "--worker-leases"]);
    if batch {
        cli.arg("--next-batch");
    }
    cli.arg("--profile-dir").arg(profile);
    if let Some(review) = confirm {
        cli.args(["--confirm-review", review]);
    }
    let result = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(result.status.code(), Some(exit));
    assert!(result.stderr.is_empty());
    let response: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(response["ok"], exit == 0);
    let raw = response.to_string();
    for hidden in ["disp-", "disposable", "worktrees", "sample-value"] {
        assert!(!raw.contains(hidden));
    }
    response
}

#[test]
#[ignore = "Hosted Windows CLI and disposable NTFS objects only"]
fn windows_cli_applies_only_the_selected_fresh_lease_batch() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-leases-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let profile = Profile(path);
    let dir = &profile.0;
    for name in ["orchestration.writer.lock", "orchestration.db"] {
        write_private_atomic(&dir.join(name), b"disposable", false).unwrap();
    }
    let trees = dir.join("worktrees");
    create_sqlite_directory(&trees).unwrap();
    let leases = trees.join(".leases");
    create_private_directory(&leases).unwrap();
    let id = format!("disp-{}", "1".repeat(32));
    let slot = leases.join(&id);
    create_private_directory(&slot).unwrap();
    let file = slot.join(format!("{id}.lease"));
    write_private_atomic(&file, b"sample-value", false).unwrap();
    let icacls = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let status = Command::new(icacls)
        .arg(&file)
        .args(["/grant", "*S-1-1-0:R"])
        .output()
        .unwrap();
    assert!(status.status.success());
    assert!(read_private(&file, 128).is_err());
    let normal = command(dir, false, None, 0);
    let preview = command(dir, true, None, 0);
    assert_eq!(preview["scope"], "worker-lease-batch");
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["selectedWorkers"], 1);
    assert_eq!(preview["remainingWorkers"], 0);
    assert_eq!(preview["changeFiles"], 1);
    assert_ne!(preview["review"], normal["review"]);
    assert_eq!(
        command(dir, true, normal["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    fs::write(&file, b"revised-sample-value").unwrap();
    assert_eq!(
        command(dir, true, preview["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    assert!(read_private(&file, 128).is_err());
    let fresh = command(dir, true, None, 0);
    let reply = command(dir, true, fresh["review"].as_str(), 0);
    assert_eq!(reply["applied"], true);
    assert_eq!(reply["review"], fresh["review"]);
    verify_private_directory(&leases).unwrap();
    assert_eq!(read_private(&file, 128).unwrap(), b"revised-sample-value");
    let final_view = command(dir, true, None, 0);
    assert_eq!(final_view["selectedWorkers"], 0);
    assert_eq!(final_view["changeFiles"], 0);
    assert_eq!(final_view["changeDirectories"], 0);
    assert_eq!(
        command(dir, true, fresh["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let cleaned = dir.clone();
    drop(profile);
    assert!(!cleaned.try_exists().unwrap());
}
