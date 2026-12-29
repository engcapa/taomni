//! Windows-only, disposable native objects and real handle conflicts.
use super::*;
use std::fs;

const A: &str = "ac18087d-168a-45b3-a6c6-f1cdcbc5a5ff";
const B: &str = "f6010109-0191-407f-a5d1-ba126188a503";
const EMPTY: &str = "215018e3-5843-417f-a8f8-de113db00261";
const BAD: &str = "3f683000-938c-4d80-910a-090000000000";

fn profile(path: &Path) {
    create_sqlite_directory(path).unwrap();
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
    ] {
        write_private_atomic(&path.join(name), b"live", false).unwrap();
    }
    create_sqlite_directory(&path.join("backups")).unwrap();
}

fn family(root: &Path, id: &str, empty: bool) -> PathBuf {
    let owner = LogonIdentity::current().unwrap();
    let share = owner.sqlite_directory_sddl() + "(A;;GR;;;WD)";
    let safety = root.join("backups").join(format!("restore-{id}"));
    create_directory_with_descriptor(&safety, &share).unwrap();
    write_private_atomic(&safety.join("0"), b"numbered", false).unwrap();
    let previous = safety.join("previous-agent");
    create_directory_with_descriptor(&previous, &share).unwrap();
    if !empty {
        let folder = ProfileDirectory::open(&previous, true).unwrap();
        let allowed = owner.private_file_sddl() + "(A;;GR;;;WD)";
        for name in crate::safety_copy::MEMBERS {
            file_with_acl(&folder, name, &allowed, b"old");
        }
    }
    previous
}

fn review(root: &Path, id: &str) -> (PreviousCopy, Vec<u8>) {
    let mut result = None;
    let done = review_previous_agent_acl(root, id, false, |p, proof| {
        result = Some((p.clone(), proof.to_vec()));
        // Even a mistaken callback cannot mutate a review-only target.
        true
    })
    .unwrap();
    assert!(done.is_none());
    result.unwrap()
}

fn refuse(root: &Path, id: &str) {
    assert!(review_previous_agent_acl(root, id, true, |_, _| panic!("unsafe review")).is_err());
}

#[test]
#[ignore = "Hosted Windows historical safety directories, SID and NTFS ACLs"]
fn native_previous_agent_pins_one_complete_read_shared_generation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    profile(root);
    assert!(
        list_previous_agents_offline(root)
            .unwrap()
            .copies
            .is_empty()
    );
    let second = family(root, B, false);
    let first = family(root, A, false);
    let empty = family(root, EMPTY, true);
    let bad = family(root, BAD, true);
    write_private_atomic(&bad.join("orchestration.db-wal"), b"orphan", false).unwrap();
    assert!(inspect_previous_agents(root, || false).is_err());
    let online = inspect_previous_agents(root, || true).unwrap();
    assert_eq!(online, list_previous_agents_offline(root).unwrap());
    assert_eq!(
        online
            .copies
            .iter()
            .map(|v| v.id.as_str())
            .collect::<Vec<_>>(),
        [A, B]
    );
    assert_eq!((online.blocked, online.empty), (1, 1));
    assert!(
        online
            .copies
            .iter()
            .all(|p| p.changes() && p.outer_read_shared)
    );
    let target = first.join("orchestration.db");
    refuse(root, EMPTY);
    refuse(root, BAD);
    refuse(root, "../unsafe");
    let (plan, prior) = review(root, A);
    assert_eq!(plan.files, crate::safety_copy::MEMBERS);
    assert_eq!(plan.change_files, plan.files);
    assert_eq!(plan.database_bytes, 3);
    assert!(plan.change_directory);
    for item in [
        target.clone(),
        first.join("orchestration.db-shm"),
        root.join(".profile-use.lock"),
        root.join("orchestration.db"),
        root.join("vault.db"),
    ] {
        let occupied = File::open(item).unwrap();
        refuse(root, A);
        drop(occupied);
    }
    let operation = root.join(".backup-operation.lock");
    write_private_atomic(&operation, b"held", false).unwrap();
    let busy = File::open(&operation).unwrap();
    assert!(inspect_previous_agents(root, || true).is_err());
    drop(busy);
    let link = root.join("other-link");
    fs::hard_link(&target, &link).unwrap();
    refuse(root, A);
    fs::remove_file(link).unwrap();
    let journal = root.join("restore_journal.json");
    write_private_atomic(&journal, b"journal", false).unwrap();
    assert!(inspect_previous_agents(root, || true).is_err());
    assert!(list_previous_agents_offline(root).is_err());
    refuse(root, A);
    assert_eq!(fs::read(&journal).unwrap(), b"journal");
    fs::remove_file(journal).unwrap();

    let extra = first.join("unrecognized");
    assert!(
        review_previous_agent_acl(root, A, true, |_, _| {
            fs::write(&extra, b"changed while pending").unwrap();
            true
        })
        .is_err()
    );
    refuse(root, A);
    fs::remove_file(extra).unwrap();
    assert!(read_private(&target, 32).is_err());
    let wrong = root.join("backups").join(format!("restore-{BAD}"));
    let source = ProfileDirectory::open(&bad, true).unwrap();
    let user = LogonIdentity::current().unwrap();
    let writable = user.private_file_sddl() + "(A;;GW;;;WD)";
    file_with_acl(&source, "orchestration.db", &writable, b"untrusted");
    drop(source);
    refuse(root, BAD);
    assert_eq!(fs::read(wrong.join("0")).unwrap(), b"numbered");

    assert!(
        review_previous_agent_acl(root, B, true, |_, current| current == prior)
            .unwrap()
            .is_none()
    );
    assert!(
        review_previous_agent_acl(root, A, true, |_, current| current == prior)
            .unwrap()
            .is_none()
    );
    let (_, proof) = review(root, A);
    let changed = review_previous_agent_acl(root, A, true, |_, current| current == proof)
        .unwrap()
        .unwrap();
    assert!(!changed.changes() && changed.outer_read_shared);
    assert_eq!(review(root, A).0, changed);
    assert!(PrivateSqliteDirectory::open(&first).is_ok());
    assert!(PrivateSqliteDirectory::open(&second).is_err());
    assert!(PrivateSqliteDirectory::open(&empty).is_err());
    assert!(PrivateSqliteDirectory::open(first.parent().unwrap()).is_err());
    for name in crate::safety_copy::MEMBERS {
        assert_eq!(read_private(&first.join(name), 32).unwrap(), b"old");
        assert!(read_private(&second.join(name), 32).is_err());
    }
    assert_eq!(
        fs::read(first.parent().unwrap().join("0")).unwrap(),
        b"numbered"
    );
    assert_eq!(fs::read(root.join("orchestration.db")).unwrap(), b"live");

    let unsafe_parent = temp.path().join("untrusted");
    create_directory_with_descriptor(
        &unsafe_parent,
        &(user.sqlite_directory_sddl() + "(A;;0x00000040;;;WD)"),
    )
    .unwrap();
    let nested = unsafe_parent.join("profile");
    profile(&nested);
    family(&nested, A, false);
    refuse(&nested, A);
    assert!(inspect_previous_agents(&nested, || true).is_err());
}
