//! Real handles and ACLs in a disposable NTFS profile, hosted Windows only.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;

const ID: &str = "344aed27-91b2-49a2-9841-ac2d0275319a";
const EPOCH: &str = "660fd00b-a944-4f6c-8fa5-e24361bdf7e6";
const MAIN: &str = "orchestration.db";
const WAL: &str = "orchestration.db-wal";
const OTHER: &str = "taomni.db";
const CONTROL: &str = "restore_journal.json";
const INTENT: &str = "restore_intent.json";
const STATE: &str = ".profile-state.json";
const LOCK: &str = ".profile-locks/profile-state.lock";
const PRIOR: &str = "backups/pre_restore_safety_copy";

fn hash(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn write(root: &Path, name: &str, data: &[u8]) {
    write_private_atomic(&root.join(name), data, false).unwrap();
}

fn broad(folder: &Path, name: &str, add: &str, content: &[u8]) {
    let owner = LogonIdentity::current().unwrap();
    let pin = ProfileDirectory::open(folder, true).unwrap();
    file_with_acl(&pin, name, &(owner.private_file_sddl() + add), content);
}

fn prepare(root: &Path) -> PathBuf {
    create_sqlite_directory(root).unwrap();
    for name in [
        "backups",
        PRIOR,
        ".pending_restore",
        ".pending_restore/databases",
        ".profile-locks",
    ] {
        create_sqlite_directory(&root.join(name)).unwrap();
    }
    for name in [
        ".profile-use.lock",
        ".mobile-mode.lock",
        ".backup-operation.lock",
        LOCK,
        ".profile-locks/vault-operations.lock",
        "orchestration.writer.lock",
        MAIN,
        OTHER,
        "notes.db",
        "vault.db",
    ] {
        write(root, name, b"current");
    }
    write(
        root,
        STATE,
        json!({"formatVersion":1,"generation":EPOCH})
            .to_string()
            .as_bytes(),
    );
    let restore = format!("restore-{ID}");
    let path = root.join("backups").join(&restore);
    create_sqlite_directory(&path).unwrap();
    create_sqlite_directory(&path.join("previous-agent")).unwrap();
    write(&root.join(PRIOR), MAIN, b"before");
    let mut entries = vec![];
    let mut files = vec![];
    for db in [MAIN, OTHER] {
        let name = format!("databases/{db}");
        write(&root.join(".pending_restore"), &name, b"staged");
        files.push(json!({"path":name,"sizeBytes":6,"sha256":hash(b"staged")}));
        for suffix in ["", "-journal", "-shm", "-wal"] {
            let n = entries.len();
            let key = n.to_string();
            let filename = format!("{db}{suffix}");
            let exists = matches!(n, 0 | 3 | 4);
            let mut row =
                json!({"path":root.join(filename),"saved":path.join(&key),"existed":exists});
            if exists {
                let data: &[u8] = match n {
                    0 => b"primary",
                    3 => b"pending",
                    _ => b"desktop",
                };
                if n == 4 {
                    write(&path, &key, data)
                } else {
                    broad(&path, &key, "(A;;GR;;;WD)", data)
                }
                row["saved_sha256"] = json!(hash(data));
            }
            entries.push(row);
        }
    }
    write(
        root,
        INTENT,
        json!({"staged_at":120,"manifest":{
            "appName":"Taomni","appVersion":"unit","createdAt":100,"backupScope":"custom",
            "formatVersion":1,"encrypted":true,"files":files
        }})
        .to_string()
        .as_bytes(),
    );
    write(
        root,
        CONTROL,
        json!({"agent_copies":{"directory":restore,"previous":[hash(b"before"),null,null,null]},
            "entries":entries,"committed":true,"plugin_owners":[],"profile_generation":EPOCH
        })
        .to_string()
        .as_bytes(),
    );
    path
}

fn review(root: &Path) -> (JournalReview, Vec<u8>) {
    let mut captured = None;
    let applied = review_committed_agent_member(root, None, |plan, proof| {
        captured = Some((plan.clone(), proof.to_vec()));
        true
    })
    .unwrap();
    assert!(applied.is_none());
    captured.unwrap()
}

fn refuse(root: &Path) {
    assert!(
        review_committed_agent_member(root, Some((ID, 0)), |_, _| panic!("unexpected review"))
            .is_err()
    );
}

fn change(root: &Path, ordinal: u32, token: &[u8]) -> Option<JournalReview> {
    review_committed_agent_member(root, Some((ID, ordinal)), |_, proof| proof == token).unwrap()
}

#[test]
#[ignore = "Hosted Windows checks original private controls, actual ACLs and per-ordinal pinning"]
fn native_committed_journal_permissions_pin_the_full_set_before_changing_one_file() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let saved = prepare(root);
    let primary = saved.join("0");
    let wal = saved.join("3");
    let guard = saved.join("4");
    let numbered = || [&primary, &wal, &guard].map(|name| fs::read(name).unwrap());
    let original = numbered();
    let markers =
        || [CONTROL, INTENT, STATE, MAIN, OTHER].map(|name| fs::read(root.join(name)).unwrap());
    let retained = markers();
    assert!(inspect_restore_parents(root, || true).is_err());
    assert!(review_restore_parent_acl(root, ID, true, |_, _, _| panic!("active journal")).is_err());
    let (view, token) = review(root);
    assert_eq!(view.id, ID);
    assert_eq!(view.remaining(), 2);
    assert_eq!(view.guarded_files, 1);
    assert_eq!(
        view.members
            .iter()
            .map(|m| (m.ordinal, m.name, m.bytes))
            .collect::<Vec<_>>(),
        [(0, MAIN, 7), (3, WAL, 7)]
    );
    assert!(change(root, 4, &token).is_none());
    assert!(change(root, 1, &token).is_none());
    assert!(change(root, 0, b"wrong").is_none());
    assert!(
        review_committed_agent_member(root, Some((EPOCH, 0)), |_, _| true)
            .unwrap()
            .is_none()
    );
    assert!(
        review_committed_agent_member(root, Some((ID, 0)), |_, _| false)
            .unwrap()
            .is_none()
    );
    for name in [
        ".mobile-mode.lock",
        ".profile-use.lock",
        ".backup-operation.lock",
        LOCK,
        ".profile-locks/vault-operations.lock",
        "orchestration.writer.lock",
        CONTROL,
        INTENT,
        STATE,
        MAIN,
        OTHER,
        "notes.db",
        "vault.db",
        ".pending_restore/databases/orchestration.db",
        "backups/pre_restore_safety_copy/orchestration.db",
    ] {
        let held = File::open(root.join(name)).unwrap();
        refuse(root);
        drop(held);
    }
    for name in [&primary, &wal, &guard] {
        let held = File::open(name).unwrap();
        refuse(root);
        drop(held);
    }
    let link = root.join("linked");
    fs::hard_link(&primary, &link).unwrap();
    refuse(root);
    fs::remove_file(link).unwrap();
    for file in [
        saved.join("03"),
        saved.join("1"),
        saved.join("previous-agent").join(MAIN),
        root.join(".pending_restore/databases").join(WAL),
        root.join(PRIOR).join(WAL),
    ] {
        write_private_atomic(&file, b"other", false).unwrap();
        refuse(root);
        fs::remove_file(file).unwrap();
    }
    let extra = saved.join("9");
    assert!(
        review_committed_agent_member(root, Some((ID, 0)), |_, _| {
            fs::write(&extra, b"later").unwrap();
            true
        })
        .is_err()
    );
    assert!(read_private(&primary, 16).is_err());
    fs::remove_file(extra).unwrap();

    for file in [
        root.join(CONTROL),
        root.join(INTENT),
        root.join(STATE),
        root.join(".pending_restore/databases").join(OTHER),
        root.join(PRIOR).join(MAIN),
        guard.clone(),
        wal.clone(),
    ] {
        let bytes = fs::read(&file).unwrap();
        let mut bad = bytes.clone();
        bad[0] ^= 1;
        fs::write(&file, bad).unwrap();
        refuse(root);
        fs::write(file, bytes).unwrap();
    }
    let marker = root.join(LOCK);
    fs::remove_file(&marker).unwrap();
    refuse(root);
    assert!(!marker.exists());
    write(root, LOCK, b"current");
    let migration = root.join("migration");
    create_sqlite_directory(&migration).unwrap();
    let transaction = migration.join("mfa-transaction.json");
    write_private_atomic(&transaction, b"active", false).unwrap();
    refuse(root);
    fs::remove_file(transaction).unwrap();
    let (_, prior) = review(root);
    write_private_atomic(&guard, b"desktop", true).unwrap();
    assert!(change(root, 0, &prior).is_none());
    assert_eq!(review(root).0, view);
    let (_, fresh) = review(root);
    let updated = change(root, 0, &fresh).unwrap();
    assert!(!updated.members[0].change && updated.members[1].change);
    assert!(change(root, 3, &fresh).is_none());
    assert!(change(root, 0, &fresh).is_none());
    assert_eq!(read_private(&primary, 16).unwrap(), b"primary");
    assert!(read_private(&wal, 16).is_err());
    let (next, proof) = review(root);
    assert_eq!(next, updated);
    assert_eq!(change(root, 3, &proof).unwrap().remaining(), 0);
    assert_eq!(review(root).0.remaining(), 0);
    assert_eq!(read_private(&wal, 16).unwrap(), b"pending");
    assert_eq!(numbered(), original);
    assert_eq!(markers(), retained);
    assert!(inspect_restore_parents(root, || true).is_err());

    // Writable history never becomes the basis of a positive test.
    for (index, ordinal, acl) in [
        (1, "0", "(A;;GW;;;WD)"),
        (2, "4", "(A;;GW;;;WD)"),
        (3, "4", "(A;;GR;;;WD)"),
    ] {
        let path = temp.path().join(format!("declined-{index}"));
        let folder = prepare(&path);
        let file = folder.join(ordinal);
        let bytes = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        broad(&folder, ordinal, acl, &bytes);
        refuse(&path);
        assert!(read_private(&folder.join("0"), 16).is_err());
        assert_eq!(fs::read(file).unwrap(), bytes);
    }
}

#[path = "windows_restart_identity_tests.rs"]
mod restart;

#[path = "windows_uncommitted_input_tests.rs"]
mod input_tests;
#[path = "windows_original_copy_tests.rs"]
mod original_copy;

#[path = "windows_rotating_member_tests.rs"]
mod rotating;

#[path = "windows_published_member_tests.rs"]
mod published;

#[path = "windows_uncommitted_member_tests.rs"]
mod uncommitted;

#[path = "windows_replaced_member_tests.rs"]
mod replaced;

#[path = "windows_closed_member_tests.rs"]
mod closed;

#[path = "windows_pending_member_tests.rs"]
mod pending;
