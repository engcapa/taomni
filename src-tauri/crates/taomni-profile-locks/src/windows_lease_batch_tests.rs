use super::*;

#[test]
#[ignore = "Hosted Windows NTFS batch review and exclusive file handles"]
fn native_lease_batch_preserves_unselected_slots_and_requires_fresh_review() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    create_sqlite_directory(&profile).unwrap();
    for marker in ["orchestration.writer.lock", "orchestration.db"] {
        write_private_atomic(&profile.join(marker), b"offline", false).unwrap();
    }
    let worktrees = profile.join("worktrees");
    create_sqlite_directory(&worktrees).unwrap();
    let identity = LogonIdentity::current().unwrap();
    let broad = identity.private_file_sddl() + "(A;;GR;;;WD)";
    let leases = worktrees.join(".leases");
    create_directory_with_descriptor(&leases, &broad).unwrap();
    let id = |n: usize| format!("disp-{n:032x}");
    let worker = |n| leases.join(id(n));
    let lease = |n| worker(n).join(format!("{}.lease", id(n)));
    for n in 0..514 {
        create_directory_with_descriptor(&worker(n), &broad).unwrap();
        if [0, 511, 513].contains(&n) {
            let folder = ProfileDirectory::open(&worker(n), true).unwrap();
            file_with_acl(&folder, &format!("{}.lease", id(n)), &broad, b"disposable");
        }
    }
    // Compatibility mode must never silently truncate the tree.
    assert!(review_worker_lease_acl(&profile, |_, _| panic!("not a complete review")).is_err());
    let preview = || {
        let mut got = None;
        assert!(
            !review_next_worker_lease_batch(&profile, |scope, evidence| {
                got = Some((scope, evidence.to_vec()));
                false
            })
            .unwrap()
        );
        got.unwrap()
    };
    let (first, old) = preview();
    assert_eq!(first.total_workers, 514);
    assert_eq!((first.selected_workers, first.remaining_workers), (512, 2));
    assert_eq!(
        (first.review.change_directories, first.review.change_files),
        (512, 2)
    );
    assert!(!first.includes_lease_root);
    // The next page is part of the receipt even though no handle is held
    // for it between the initial inspection and the approval.
    std::fs::write(lease(513), b"replacement outside this batch").unwrap();
    assert!(!review_next_worker_lease_batch(&profile, |_, fresh| fresh == old).unwrap());
    assert!(verify_private_directory(&worker(0)).is_err());
    let outside = worker(513).join("unknown.txt");
    std::fs::write(&outside, b"foreign").unwrap();
    assert!(review_next_worker_lease_batch(&profile, |_, _| panic!("unknown file")).is_err());
    std::fs::remove_file(outside).unwrap();
    let held = File::open(lease(513)).unwrap();
    assert!(review_next_worker_lease_batch(&profile, |_, _| panic!("busy file")).is_err());
    drop(held);
    assert!(
        review_next_worker_lease_batch(&profile, |_, _| {
            std::fs::write(lease(513), b"late change").unwrap();
            true
        })
        .is_err()
    );
    assert!(verify_private_directory(&worker(0)).is_err());
    let (_, one) = preview();
    assert!(review_next_worker_lease_batch(&profile, |_, fresh| fresh == one).unwrap());
    for n in 0..512 {
        verify_private_directory(&worker(n)).unwrap();
    }
    assert_eq!(read_private(&lease(511), 128).unwrap(), b"disposable");
    assert!(verify_private_directory(&leases).is_err());
    assert!(verify_private_directory(&worker(512)).is_err());
    assert!(read_private(&lease(513), 128).is_err());
    assert!(!review_next_worker_lease_batch(&profile, |_, fresh| fresh == one).unwrap());
    let (last, two) = preview();
    assert!(last.includes_lease_root);
    assert_eq!((last.selected_workers, last.remaining_workers), (2, 0));
    assert_eq!(
        (last.review.change_directories, last.review.change_files),
        (3, 1)
    );
    assert!(review_next_worker_lease_batch(&profile, |_, fresh| fresh == two).unwrap());
    verify_private_directory(&leases).unwrap();
    verify_private_directory(&worker(513)).unwrap();
    assert_eq!(read_private(&lease(513), 128).unwrap(), b"late change");
    let (clean, _) = preview();
    assert_eq!(clean.selected_workers, 0);
    assert_eq!(
        (clean.review.change_directories, clean.review.change_files),
        (0, 0)
    );
    assert!(!review_next_worker_lease_batch(&profile, |_, _| true).unwrap());
}
