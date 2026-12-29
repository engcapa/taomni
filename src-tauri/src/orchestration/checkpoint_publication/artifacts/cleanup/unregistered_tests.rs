//! Metadata-only local fixtures. No Git process, lock intervention or
//! modification of the actual repository in these ordinary unit tests.
use super::*;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

const RECEIPT: &str = "artifact.retire.v1.unregistered.wt-d-1";

fn admin(f: &Fixture) -> PathBuf {
    f.origin.repo.common.join("worktrees").join(&f.origin.admin)
}

fn detached(f: &Fixture) -> PathBuf {
    f._temp.path().join("outside-original-directory")
}

fn baseline(f: &Fixture) -> Value {
    // Set up only the disposable checkout, without relying on a caller's
    // umask or changing it for other tests. Never relax the real checks.
    let o = &f.origin;
    for path in [
        o.repo.root.as_path(),
        o.repo.common.as_path(),
        &o.repo.common.join("worktrees"),
        o.checkout.parent().unwrap(),
        o.checkout.as_path(),
    ] {
        assert!(path.starts_with(f._temp.path().canonicalize().unwrap()));
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::set_permissions(o.checkout.join(".git"), fs::Permissions::from_mode(0o600)).unwrap();
    let read = compare(f);
    assert_eq!(read["status"], "matched", "{read}");
    let before = call(f, confirm("keep", &read)).unwrap();
    assert_eq!(before["status"], "kept");
    assert!(saved(f).unwrap()["linked"]["checkout"].is_string());
    before
}

fn isolated() -> Fixture {
    let f = present();
    baseline(&f);
    fs::rename(admin(&f), detached(&f)).unwrap();
    f
}
fn action(op: Value) -> Value {
    json!({"type":"unregistered","action":op})
}
fn request(f: &Fixture, op: Value) -> Result<Value> {
    f.call("main", action(op))
}
fn view(f: &Fixture) -> Value {
    request(f, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn check(f: &Fixture) -> Value {
    let initial = view(f);
    assert_eq!(initial["status"], "unregisteredInspection", "{initial}");
    request(f, confirm("verify", &initial)).unwrap()
}
fn record(f: &Fixture) -> Value {
    let result = check(f);
    assert_eq!(result["status"], "unregisteredReady", "{result}");
    request(f, confirm("record", &result)).unwrap()
}
fn stored(f: &Fixture) -> Option<Value> {
    read(&*f.owner.store_guard().unwrap(), RECEIPT).unwrap()
}
fn restart(f: &mut Fixture) {
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    let old = std::mem::replace(
        &mut f.owner,
        OrchestrationService::open_in_memory("temporary").unwrap(),
    );
    drop(old);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
}

#[test]
fn r606_original_checkout_and_prior_file_receipt_can_be_preserved_once_with_unavailable_lock_state()
{
    let mut f = isolated();
    let initial = f.state();
    let prior = saved(&f).unwrap();
    let pointer = fs::read(f.origin.checkout.join(".git")).unwrap();
    let hidden = fs::read(detached(&f).join("locked")).unwrap();
    let first = view(&f);
    assert_eq!(first["status"], "unregisteredInspection", "{first}");
    assert_eq!(first["retainedAtMs"], prior["time"]);
    assert_eq!(first["directoryPresent"], true);
    assert_eq!(first["lockedAtBaseline"], true);
    assert_eq!(first["currentLockKnown"], false);
    assert_eq!(first["limitEntries"], 128);
    assert_eq!(first["limitBytes"], 16 * 1024 * 1024);
    let pending = request(&f, confirm("verify", &first)).unwrap();
    assert_eq!(pending["status"], "unregisteredReady", "{pending}");
    assert_eq!(pending["inspection"], first["review"]);
    assert_ne!(pending["review"], first["review"]);
    assert_eq!(pending["expiresAtMs"], first["expiresAtMs"]);
    assert!(stored(&f).is_none());
    assert!(request(&f, confirm("record", &first)).is_err());
    let done = request(&f, confirm("record", &pending)).unwrap();
    assert_eq!(done["status"], "unregisteredRecorded");
    assert_eq!(done["review"], pending["review"]);
    assert_eq!(done["retainedAtMs"], prior["time"]);
    assert_eq!(done["files"], 1);
    assert_eq!(done["bytes"], 8);
    for key in [
        "quarantined",
        "cleanupPending",
        "checkoutPresent",
        "adminMissingHere",
        "lockedAtBaseline",
    ] {
        assert_eq!(done[key], true);
    }
    assert_eq!(done["filesChanged"], false);
    assert_eq!(done["currentLockKnown"], false);
    assert!(request(&f, confirm("record", &pending)).is_err());
    assert!(f.item().is_err());
    assert_eq!(inspect(&f)["reason"], "otherReceipt");
    assert_eq!(
        f.call(
            "main",
            json!({"type":"registration","action":{"type":"inspect","worktreeId":ID}})
        )
        .unwrap()["reason"],
        "otherReceipt"
    );
    assert_eq!(
        f.call("main", json!({"type":"list"})).unwrap()["items"][0]["state"],
        "protected"
    );
    let audit: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='worktree.unregistered.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&audit).unwrap()["receipt"],
        done
    );
    for raw in [
        audit,
        first.to_string(),
        pending.to_string(),
        done.to_string(),
        stored(&f).unwrap().to_string(),
    ] {
        for secret in [
            "guide.txt",
            "private reason",
            "outside-original-directory",
            ".git",
            BRANCH,
            f.origin.checkout.to_str().unwrap(),
            f.origin.repo.root.to_str().unwrap(),
            &f.origin.head,
            &f.origin.admin_id,
        ] {
            assert!(!raw.contains(secret), "{secret}");
        }
    }
    restart(&mut f);
    let same = check(&f);
    assert_eq!(same["status"], "unregisteredSame");
    assert_eq!(same["previousAtMs"], done["recordedAtMs"]);
    assert!(same["review"].is_null());
    assert_eq!(f.state(), initial);
    assert_eq!(saved(&f), Some(prior));
    assert_eq!(fs::read(f.origin.checkout.join(".git")).unwrap(), pointer);
    assert_eq!(
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(detached(&f).join("locked")).unwrap(), hidden);
    assert!(!admin(&f).exists());
    active(&f);
}

#[test]
fn r606_original_common_directory_can_attest_a_missing_parent_but_not_a_local_rename_or_replacement()
 {
    let f = present();
    baseline(&f);
    let dirs = f.origin.repo.common.join("worktrees");
    let moved = f.origin.repo.common.join("moved");
    fs::rename(&dirs, &moved).unwrap();
    assert_eq!(check(&f)["reason"], "conflict");
    fs::rename(&moved, detached(&f)).unwrap();
    let ready = check(&f);
    assert_eq!(ready["status"], "unregisteredReady", "{ready}");
    assert_eq!(ready["directoryPresent"], false);
    fs::DirBuilder::new().mode(0o700).create(&dirs).unwrap();
    assert_ne!(
        request(&f, confirm("record", &ready)).unwrap()["status"],
        "unregisteredRecorded"
    );
    assert_eq!(view(&f)["reason"], "identity");
    assert!(stored(&f).is_none());
    fs::rename(&dirs, f._temp.path().join("replacement")).unwrap();
    assert_eq!(record(&f)["directoryPresent"], false);
    fs::rename(detached(&f), &dirs).unwrap();
    let returned = view(&f);
    assert_eq!(returned["reason"], "partial");
    assert!(returned["previousAtMs"].is_i64());
    active(&f);
}

#[test]
fn r606_files_without_a_linked_baseline_or_with_incomplete_audit_never_authorize_the_new_scope() {
    let f = present();
    fs::rename(admin(&f), detached(&f)).unwrap();
    assert_eq!(view(&f)["reason"], "noBaseline");
    assert_eq!(inspect(&f)["reason"], "partial");
    assert!(stored(&f).is_none());
    for sql in [
        "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.retained.%'",
        "DELETE FROM audit_log WHERE policy='worktree.retained.v1'",
        "UPDATE settings SET updated_at=1 WHERE key LIKE 'artifact.retire.v1.retained.%'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.linked') WHERE key LIKE 'artifact.retire.v1.retained.%'",
        "UPDATE settings SET value_json=json_set(value_json,'$.linked.directory','1:123') WHERE key LIKE 'artifact.retire.v1.retained.%'",
        "UPDATE worktrees SET owner_dispatch_id='other'",
        "UPDATE settings SET value_json=json_set(value_json,'$.verifiedAtMs',99) WHERE key LIKE 'artifact.retire.v1.checkout.%'",
        "INSERT INTO settings(key,value_json,updated_at) SELECT 'artifact.retire.v1.checkout.another',value_json,updated_at FROM settings WHERE key LIKE 'artifact.retire.v1.checkout.%'",
    ] {
        let f = isolated();
        f.set(sql);
        let result = view(&f);
        assert_eq!(result["status"], "protected", "{sql}");
        assert!(result.get("review").is_none());
        assert!(stored(&f).is_none());
    }
}

#[test]
fn r606_changed_same_size_reverted_or_replaced_file_cannot_be_kept_or_adopted_as_a_new_baseline() {
    for fault in [
        "different",
        "restored",
        "replaced",
        "link",
        "pointer",
        "tree",
        "busy",
    ] {
        let f = isolated();
        let original = saved(&f);
        let compare = check(&f);
        let file = f.origin.checkout.join("guide.txt");
        let pointer = f.origin.checkout.join(".git");
        let other = f._temp.path().join("outside");
        match fault {
            "different" => fs::write(file, b"shorter!").unwrap(),
            "restored" => {
                fs::write(&file, b"changed!").unwrap();
                fs::write(&file, b"original").unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(file)
                    .unwrap()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(60))
                    .unwrap();
            }
            "replaced" => {
                fs::rename(&file, other).unwrap();
                fs::write(file, b"original").unwrap();
            }
            "link" => fs::hard_link(file, other).unwrap(),
            "pointer" => {
                let text = fs::read(&pointer).unwrap();
                fs::rename(&pointer, other).unwrap();
                fs::write(pointer, text).unwrap();
            }
            "tree" => {
                fs::rename(&f.origin.checkout, other).unwrap();
                fs::create_dir(&f.origin.checkout).unwrap();
            }
            "busy" => fs::write(f.origin.repo.common.join("packed-refs.lock"), b"pending").unwrap(),
            _ => unreachable!(),
        }
        let outcome = request(&f, confirm("record", &compare));
        if let Ok(v) = outcome {
            assert_eq!(v["status"], "protected", "{fault}");
        }
        assert!(stored(&f).is_none(), "{fault}");
        assert_eq!(saved(&f), original);
        active(&f);
    }
}

#[test]
fn r606_conflicting_peer_registration_admin_alias_or_branch_and_metadata_races_fail_closed() {
    for change in [
        "alias", "rename", "occupied", "branch", "redirect", "symbolic", "packed", "write",
    ] {
        let f = isolated();
        let old = check(&f);
        let common = &f.origin.repo.common;
        let peer = common.join("worktrees/other");
        match change {
            "alias" => fs::create_dir(common.join("worktrees/D-1")).unwrap(),
            "rename" => fs::rename(detached(&f), &peer).unwrap(),
            "symbolic" => symlink(detached(&f), &peer).unwrap(),
            "packed" => fs::write(
                common.join("packed-refs"),
                format!("{} refs/heads/{BRANCH}\n", "b".repeat(40)),
            )
            .unwrap(),
            "write" => fs::write(common.join("refs/heads").join(BRANCH), "b".repeat(40)).unwrap(),
            _ => {
                fs::create_dir(&peer).unwrap();
                let path = if change == "occupied" {
                    f.origin.checkout.join(".git")
                } else {
                    f._temp.path().join("other/.git")
                };
                fs::write(peer.join("gitdir"), format!("{}\n", path.display())).unwrap();
                fs::write(peer.join("commondir"), "../..\n").unwrap();
                let name = if change == "branch" { BRANCH } else { "other" };
                fs::write(peer.join("HEAD"), format!("ref: refs/heads/{name}\n")).unwrap();
                if change == "redirect" {
                    fs::write(
                        common.join("refs/heads/other"),
                        format!("ref: refs/heads/{BRANCH}\n"),
                    )
                    .unwrap();
                }
            }
        }
        let attempted = request(&f, confirm("record", &old));
        assert!(
            attempted.is_err() || attempted.unwrap()["status"] == "protected",
            "{change}"
        );
        let checked = view(&f);
        let result = if checked["status"] == "unregisteredInspection" {
            request(&f, confirm("verify", &checked)).unwrap()
        } else {
            checked
        };
        assert_eq!(result["status"], "protected", "{change}");
        assert!(stored(&f).is_none());
        active(&f);
    }
}

#[path = "unregistered_decision_tests.rs"]
mod decisions;
