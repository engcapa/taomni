use super::*;

#[test]
#[ignore = "Hosted Windows ACL, real archive, restore intent and restart"]
fn native_agent_restore_rechecks_a_reviewed_safety_copy_before_staging() {
    use crate::backup::restore::apply_pending_restore;
    use taomni_profile_locks::{
        ProfileRestoreLease, ProfileRoot,
        windows_private_files::{review_safety_copy_acl, write_private_atomic},
    };
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (tmp, root) = folder();
    let lease_root = ProfileRoot::prepare(&root).unwrap();
    let _generation = crate::runtime::generation::current(&root).unwrap();
    drop(ProfileRestoreLease::try_acquire(&lease_root).unwrap());
    for name in [
        "taomni.db",
        "vault.db",
        "notes.db",
        "orchestration.writer.lock",
    ] {
        write_private_atomic(&root.join(name), b"offline marker", false).unwrap();
    }
    let mut current = OrchestrationStore::open(&root.join(DATABASE), "old").unwrap();
    current.save_max_concurrent_slots(4).unwrap();
    drop(current);
    let path = archive(&tmp, "windows", true);
    let book = Reviews::default();
    let base = root.join("backups");
    let rolling = base.join("pre_restore_safety_copy");
    Directory::create(&base).unwrap();
    Directory::create(&rolling).unwrap();
    let old = rolling.join(DATABASE);
    write_private_atomic(&old, b"earlier copy", false).unwrap();
    let share = || {
        let cmd =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
        let out = std::process::Command::new(cmd)
            .arg(&old)
            .args(["/grant", "*S-1-1-0:R"])
            .output()
            .unwrap();
        assert!(out.status.success());
    };
    let repair = |staged: bool| {
        let mut proof = vec![];
        assert!(
            !review_safety_copy_acl(&root, |plan, snapshot| {
                assert_eq!(plan.staged_intent, staged);
                assert!(plan.live_database);
                assert_eq!(plan.change_files, [DATABASE]);
                proof = snapshot.to_vec();
                false
            })
            .unwrap()
        );
        assert!(review_safety_copy_acl(&root, |_, snapshot| snapshot == proof).unwrap());
    };
    let first = ticket(&book, &root, &path);
    share();
    assert_eq!(
        book.stage(&root, &path, None, Some(&first), &owner(), owner, || Ok(()))
            .unwrap_err(),
        "AGENT_SAFETY_COPY_REVIEW_REQUIRED"
    );
    no_publication(&root);
    assert!(book.inspect(&root, &path, None, &owner(), owner).is_err());
    repair(false);
    let fresh = ticket(&book, &root, &path);
    book.stage(&root, &path, None, Some(&fresh), &owner(), owner, || Ok(()))
        .unwrap();
    let bytes = fs::read(root.join(RESTORE_INTENT_FILE)).unwrap();
    // A previously staged release can encounter the same condition only
    // on restart. The offline repair must retain the original intent.
    share();
    {
        let _exclusive = ProfileRestoreLease::try_acquire(&lease_root).unwrap();
        assert!(apply_pending_restore(&root).is_err());
        assert!(!root.join(JOURNAL_FILE).exists());
    }
    repair(true);
    assert_eq!(fs::read(root.join(RESTORE_INTENT_FILE)).unwrap(), bytes);
    let _exclusive = ProfileRestoreLease::try_acquire(&lease_root).unwrap();
    apply_pending_restore(&root).unwrap();
    no_publication(&root);
    assert_eq!(
        OrchestrationStore::open(&root.join(DATABASE), "new")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
    assert_eq!(
        OrchestrationStore::open_read_only(&old, "old")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
}
