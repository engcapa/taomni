//! Real security descriptors, sharing conflicts and handle reuse are
//! exercised only by the hosted Windows job on disposable local NTFS.
use super::*;
use std::fs;

const A: &str = "ac18087d-168a-45b3-a6c6-f1cdcbc5a5ff";
const B: &str = "f6010109-0191-407f-a5d1-ba126188a503";
const EMPTY: &str = "215018e3-5843-417f-a8f8-de113db00261";
const SHARED: &str = "3f683000-938c-4d80-910a-090000000000";

fn prepare(root: &Path) {
    create_sqlite_directory(root).unwrap();
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
        "restore_intent.json",
    ] {
        write_private_atomic(&root.join(name), b"live", false).unwrap();
    }
}

fn create(root: &Path, id: &str) -> PathBuf {
    let owner = LogonIdentity::current().unwrap();
    let acl = owner.sqlite_directory_sddl() + "(A;;GR;;;WD)";
    let path = root.join("backups").join(format!("restore-{id}"));
    create_directory_with_descriptor(&path, &acl).unwrap();
    let previous = path.join("previous-agent");
    if id == SHARED {
        create_directory_with_descriptor(&previous, &acl).unwrap();
    } else {
        create_sqlite_directory(&previous).unwrap();
    }
    if id != EMPTY {
        for name in ["orchestration.db", "orchestration.db-wal"] {
            write_private_atomic(&previous.join(name), b"prior", false).unwrap();
        }
    }
    for n in ["0", "23"] {
        write_private_atomic(&path.join(n), b"guard", false).unwrap();
    }
    path
}

fn review(root: &Path, id: &str) -> (RestoreParent, Vec<u8>) {
    let mut result = None;
    let applied = review_restore_parent_acl(root, id, false, |plan, sizes, proof| {
        assert_eq!(
            sizes
                .iter()
                .map(|(&n, &size)| (n, size))
                .collect::<Vec<_>>(),
            [(0, 5), (23, 5)]
        );
        result = Some((plan.clone(), proof.to_vec()));
        true
    })
    .unwrap();
    assert!(applied.is_none());
    result.unwrap()
}

fn refuse(root: &Path, id: &str) {
    assert!(
        review_restore_parent_acl(root, id, true, |_, _, _| panic!("unexpected review")).is_err()
    );
}

#[test]
#[ignore = "Hosted Windows historical restore parent, NTFS ACL, identity and sharing conflicts"]
fn native_restore_parent_limits_changes_to_one_reviewed_directory() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    prepare(root);
    let base = root.join("backups");
    create_sqlite_directory(&base).unwrap();
    let first = create(root, A);
    let other = create(root, B);
    create(root, EMPTY);
    create(root, SHARED);
    let operation = root.join(".backup-operation.lock");
    refuse(root, A);
    assert!(inspect_restore_parents(root, || true).is_err());
    assert!(!operation.exists());
    write_private_atomic(&operation, b"", false).unwrap();
    assert!(inspect_restore_parents(root, || false).is_err());
    let list = inspect_restore_parents(root, || true).unwrap();
    assert_eq!(list, list_restore_parents_offline(root).unwrap());
    assert!(!list.backups_read_shared);
    assert_eq!((list.empty, list.needs_previous, list.blocked), (1, 1, 0));
    assert_eq!(
        list.parents
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        [A, B]
    );
    assert!(list.parents.iter().all(|p| p.change_directory
        && p.database_bytes == 5
        && p.numbered_files == 2
        && p.numbered_bytes == 10));
    refuse(root, EMPTY);
    refuse(root, SHARED);
    refuse(root, "latest");
    let (plan, token) = review(root, A);
    assert_eq!(plan, list.parents[0]);
    assert!(
        review_restore_parent_acl(root, A, true, |_, _, _| false)
            .unwrap()
            .is_none()
    );
    assert!(
        review_restore_parent_acl(root, B, true, |_, _, proof| proof == token)
            .unwrap()
            .is_none()
    );
    let child = first.join("previous-agent/orchestration.db");
    let guard = first.join("23");
    for item in [
        child.clone(),
        guard.clone(),
        operation.clone(),
        root.join(".profile-use.lock"),
        root.join("orchestration.db"),
        root.join("restore_intent.json"),
        root.join("orchestration.writer.lock"),
    ] {
        let held = File::open(&item).unwrap();
        refuse(root, A);
        if item == operation {
            assert!(inspect_restore_parents(root, || true).is_err());
        }
        drop(held);
    }
    let journal = root.join("restore_journal.json");
    write_private_atomic(&journal, b"unfinished", false).unwrap();
    assert!(inspect_restore_parents(root, || true).is_err());
    refuse(root, A);
    assert_eq!(fs::read(&journal).unwrap(), b"unfinished");
    fs::remove_file(journal).unwrap();

    let link = root.join("linked");
    fs::hard_link(&guard, &link).unwrap();
    refuse(root, A);
    fs::remove_file(link).unwrap();
    for name in ["023", "extra"] {
        let file = first.join(name);
        write_private_atomic(&file, b"unknown", false).unwrap();
        refuse(root, A);
        fs::remove_file(file).unwrap();
    }
    let user = LogonIdentity::current().unwrap();
    for suffix in ["(A;;GR;;;WD)", "(A;;GW;;;WD)"] {
        let pinned = ProfileDirectory::open(&first, true).unwrap();
        file_with_acl(&pinned, "9", &(user.private_file_sddl() + suffix), b"other");
        drop(pinned);
        refuse(root, A);
        assert_eq!(inspect_restore_parents(root, || true).unwrap().blocked, 1);
        assert_eq!(fs::read(first.join("9")).unwrap(), b"other");
        fs::remove_file(first.join("9")).unwrap();
    }
    let added = first.join("47");
    assert!(
        review_restore_parent_acl(root, A, true, |_, _, _| {
            fs::write(&added, b"unexpected new member").unwrap();
            true
        })
        .is_err()
    );
    assert_eq!(fs::read(&added).unwrap(), b"unexpected new member");
    fs::remove_file(added).unwrap();
    let (_, proof) = review(root, A);
    write_private_atomic(&guard, b"guard", true).unwrap();
    assert!(
        review_restore_parent_acl(root, A, true, |_, _, new| new == proof)
            .unwrap()
            .is_none()
    );
    assert!(PrivateSqliteDirectory::open(&first).is_err());
    let (_, proof) = review(root, A);
    let changed = review_restore_parent_acl(root, A, true, |p, _, new| p == &plan && new == proof)
        .unwrap()
        .unwrap();
    assert_eq!(
        changed,
        RestoreParent {
            change_directory: false,
            ..plan
        }
    );
    assert_eq!(review(root, A).0, changed);
    assert!(PrivateSqliteDirectory::open(&first).is_ok());
    assert!(PrivateSqliteDirectory::open(&other).is_err());
    let previous = inspect_previous_agents(root, || true).unwrap();
    let copy = previous.copies.iter().find(|p| p.id == A).unwrap();
    assert!(!copy.changes() && !copy.outer_read_shared);
    assert!(
        previous
            .copies
            .iter()
            .any(|p| p.id == B && p.outer_read_shared)
    );
    assert_eq!(fs::read(&guard).unwrap(), b"guard");
    assert_eq!(fs::read(&child).unwrap(), b"prior");
    assert_eq!(fs::read(root.join("restore_intent.json")).unwrap(), b"live");
    assert_eq!(fs::read(root.join("orchestration.db")).unwrap(), b"live");

    // Never traverse a broadly readable backup parent to produce a
    // list or let its contents authorize fixing it through this mode.
    let legacy = temp.path().join("legacy");
    prepare(&legacy);
    write_private_atomic(&legacy.join(".backup-operation.lock"), b"", false).unwrap();
    create_directory_with_descriptor(
        &legacy.join("backups"),
        &(user.sqlite_directory_sddl() + "(A;;GR;;;WD)"),
    )
    .unwrap();
    create(&legacy, A);
    assert_eq!(
        inspect_restore_parents(&legacy, || true).unwrap(),
        RestoreParents {
            backups_read_shared: true,
            ..Default::default()
        }
    );
    refuse(&legacy, A);
}
