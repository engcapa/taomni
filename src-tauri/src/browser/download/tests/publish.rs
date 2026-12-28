use super::*;

fn temp_dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn target_resolution_rejects_relative_traversal_and_links() {
    assert_eq!(
        resolve_target("relative.txt")
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("target-relative")
    );
    let dir = temp_dir();
    let traversal = dir.path().join("nested").join("..").join("outside.txt");
    assert_eq!(
        resolve_target(traversal.to_str().unwrap())
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("target-traversal")
    );
    let existing = dir.path().join("existing.txt");
    std::fs::write(&existing, b"old").unwrap();
    let resolved = resolve_target(existing.to_str().unwrap()).unwrap();
    assert!(resolved.target_identity.existed);
    assert_eq!(resolved.target_identity.len, Some(3));
    assert_eq!(resolved.target, std::fs::canonicalize(&existing).unwrap());
    let missing = dir.path().join("new.txt");
    let resolved = resolve_target(missing.to_str().unwrap()).unwrap();
    assert!(!resolved.target_identity.existed);

    #[cfg(unix)]
    {
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&existing, &link).unwrap();
        assert_eq!(
            resolve_target(link.to_str().unwrap())
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("target-symlink")
        );
    }
    assert_eq!(
        resolve_target(dir.path().join("gone").join("x").to_str().unwrap())
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("target-parent-missing")
    );
}

#[tokio::test]
async fn publishing_to_absent_target_succeeds_and_keeps_old_file_until_replaced() {
    let dir = temp_dir();
    let target = dir.path().join("out.bin");
    let resolved = resolve_target(target.to_str().unwrap()).unwrap();
    let partial = partial_path_for(&resolved.canonical_parent, "task-a");
    let mut file = open_partial_fresh(&partial, &resolved.canonical_parent, "task-a")
        .unwrap()
        .into_std()
        .await;
    file.write_all(b"new-content").unwrap();
    file.sync_all().unwrap();
    drop(file);
    publish_partial(&PublishRequest {
        partial: &partial,
        target: &resolved.target,
        file_name: &resolved.file_name,
        task_id: "task-a",
        overwrite: false,
        dir_identity: &resolved.dir_identity,
        recorded_target: &resolved.target_identity,
    })
    .unwrap();
    assert_eq!(std::fs::read(&resolved.target).unwrap(), b"new-content");
    assert!(!partial.exists());

    // Overwrite requires a matching identity snapshot.
    let old = std::fs::read(&resolved.target).unwrap();
    let snapshot = resolve_target(target.to_str().unwrap()).unwrap();
    let partial2 = partial_path_for(&snapshot.canonical_parent, "task-b");
    let mut file2 = open_partial_fresh(&partial2, &snapshot.canonical_parent, "task-b")
        .unwrap()
        .into_std()
        .await;
    file2.write_all(b"replacement").unwrap();
    file2.sync_all().unwrap();
    drop(file2);
    let wrong = TargetIdentity {
        len: Some(999),
        ..snapshot.target_identity.clone()
    };
    let error = publish_partial(&PublishRequest {
        partial: &partial2,
        target: &snapshot.target,
        file_name: &snapshot.file_name,
        task_id: "task-b",
        overwrite: true,
        dir_identity: &snapshot.dir_identity,
        recorded_target: &wrong,
    })
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::OverwriteRequired);
    assert_eq!(error.detail_id.as_deref(), Some("target-changed"));
    assert_eq!(std::fs::read(&resolved.target).unwrap(), old);
    assert!(partial2.exists());

    publish_partial(&PublishRequest {
        partial: &partial2,
        target: &snapshot.target,
        file_name: &snapshot.file_name,
        task_id: "task-b",
        overwrite: true,
        dir_identity: &snapshot.dir_identity,
        recorded_target: &snapshot.target_identity,
    })
    .unwrap();
    assert_eq!(std::fs::read(&resolved.target).unwrap(), b"replacement");
}

#[tokio::test]
async fn no_overwrite_refuses_existing_target_and_preserves_both_files() {
    let dir = temp_dir();
    let target = dir.path().join("keep.bin");
    std::fs::write(&target, b"user-file").unwrap();
    let resolved = resolve_target(target.to_str().unwrap()).unwrap();
    // Claim the target did not exist when the path was chosen.
    let recorded = TargetIdentity::default();
    let partial = partial_path_for(&resolved.canonical_parent, "task-c");
    let mut file = open_partial_fresh(&partial, &resolved.canonical_parent, "task-c")
        .unwrap()
        .into_std()
        .await;
    file.write_all(b"downloaded").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let error = publish_partial(&PublishRequest {
        partial: &partial,
        target: &resolved.target,
        file_name: &resolved.file_name,
        task_id: "task-c",
        overwrite: false,
        dir_identity: &resolved.dir_identity,
        recorded_target: &recorded,
    })
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::OverwriteRequired);
    assert_eq!(error.detail_id.as_deref(), Some("overwrite-required"));
    assert_eq!(std::fs::read(&target).unwrap(), b"user-file");
    assert!(partial.exists());
}

#[tokio::test]
async fn partial_identity_rejects_wrong_name_and_links() {
    let dir = temp_dir();
    let parent = dir.path().canonicalize().unwrap();
    let wrong = parent.join("other.part");
    std::fs::write(&wrong, b"x").unwrap();
    assert_eq!(
        inspect_partial(&wrong, &parent, "task-1")
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("partial-identity")
    );
    let partial = partial_path_for(&parent, "task-1");
    std::fs::write(&partial, b"12345").unwrap();
    assert_eq!(
        inspect_partial(&partial, &parent, "task-1").unwrap(),
        PartialInspection {
            exists: true,
            len: 5
        }
    );
    #[cfg(unix)]
    {
        let other = parent.join("victim.txt");
        std::fs::write(&other, b"victim").unwrap();
        std::fs::remove_file(&partial).unwrap();
        std::os::unix::fs::symlink(&other, &partial).unwrap();
        assert_eq!(
            inspect_partial(&partial, &parent, "task-1")
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("partial-invalid")
        );
        assert_eq!(
            remove_partial(&partial, &parent, "task-1")
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("partial-invalid")
        );
        assert_eq!(std::fs::read(&other).unwrap(), b"victim");
    }
}

#[test]
fn dedupe_key_is_stable_and_hides_url() {
    let key = dedupe_key_for(
        "https://example.org/a?token=secret",
        Path::new("/tmp/out.bin"),
    );
    assert_eq!(key.len(), 64);
    assert!(!key.contains("secret"));
    assert_eq!(
        key,
        dedupe_key_for(
            "https://example.org/a?token=secret",
            Path::new("/tmp/out.bin")
        )
    );
    assert_ne!(
        key,
        dedupe_key_for(
            "https://example.org/a?token=secret",
            Path::new("/tmp/other.bin")
        )
    );
}

#[test]
fn concurrent_no_replace_publishes_exactly_one_complete_file() {
    use std::sync::{Arc, Barrier};
    let dir = temp_dir();
    let dest = dir.path().join("chosen");
    let workers = Arc::new(Barrier::new(2));
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = [b"alpha".as_slice(), b"beta".as_slice()]
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| {
                let src = dir.path().join(format!("partial-{i}"));
                let dest = dest.clone();
                let workers = workers.clone();
                std::fs::write(&src, bytes).unwrap();
                scope.spawn(move || {
                    workers.wait();
                    let status = rename_noreplace(&src, &dest);
                    (src, bytes, status)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(
        results
            .iter()
            .filter(|(_, _, status)| status.is_ok())
            .count(),
        1
    );
    for (src, bytes, status) in results {
        match status {
            Ok(()) => {
                assert!(!src.exists());
                assert_eq!(std::fs::read(&dest).unwrap(), bytes);
            }
            Err(e) => {
                assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
                assert_eq!(std::fs::read(&src).unwrap(), bytes);
            }
        }
    }
}

#[tokio::test]
async fn opening_a_staging_path_never_truncates_a_linked_file() {
    let dir = temp_dir();
    let parent = dir.path().canonicalize().unwrap();
    let regular = parent.join("owner-file");
    std::fs::write(&regular, b"preserve").unwrap();
    let partial = partial_path_for(&parent, "test-hardlink");
    std::fs::hard_link(&regular, &partial).unwrap();
    assert!(open_partial_fresh(&partial, &parent, "test-hardlink").is_err());
    assert!(reset_partial(&partial, &parent, "test-hardlink").is_err());
    assert!(hash_for_publish(&partial).await.is_err());
    assert_eq!(std::fs::read(regular).unwrap(), b"preserve");
}
