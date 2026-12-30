//! Only short synthetic byte sequences. The native suite is responsible
//! for download, OS ownership, permission and installed-model evidence.
use super::*;
use crate::asr::models::download::publish_verified_cancellable;
use tokio::io::AsyncWriteExt;

pub(super) const SHORT: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn example() -> catalog::Model {
    catalog::Model {
        id: "whisper-base",
        filename: "sample.bin",
        bytes: 3,
        sha256: SHORT,
    }
}

#[tokio::test]
async fn r706_private_import_cannot_overwrite_a_paused_download_or_a_previous_import() {
    let root = tempfile::tempdir().unwrap();
    let paused = root.path().join("model.bin.part");
    let previous = root.path().join("model.bin.import.part");
    fs::write(&paused, b"prefix").unwrap();
    fs::write(&previous, b"old").unwrap();
    let (mut writer, path) = import(root.path()).unwrap();
    let (other, rejected) = import(root.path()).unwrap();
    assert_ne!(path.to_path_buf(), rejected.to_path_buf());
    let cleanup = rejected.to_path_buf();
    drop(other);
    drop(rejected);
    assert!(!cleanup.exists());
    writer.write_all(b"abc").await.unwrap();
    writer.flush().await.unwrap();
    drop(writer);
    let target = root.path().join("model.bin");
    publish_verified_cancellable(&example(), &path, &target, None).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"abc");
    assert_eq!(fs::read(&paused).unwrap(), b"prefix");
    assert_eq!(fs::read(&previous).unwrap(), b"old");
    assert!(!path.exists());
}

#[tokio::test]
async fn r706_only_the_observed_partial_can_be_resumed_or_truncated_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.part");
    let cancel = CancellationToken::new();
    let mut first = Snapshot::writer(&path, None, 0, &cancel).await.unwrap();
    first.write_all(b"a").await.unwrap();
    first.flush().await.unwrap();
    drop(first);
    assert!(Snapshot::writer(&path, None, 0, &cancel).await.is_err());
    let seen = Snapshot::read(&path).await.unwrap();
    assert!(Snapshot::writer(&path, seen, 2, &cancel).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"a");
    let seen = Snapshot::read(&path).await.unwrap();
    let mut second = Snapshot::writer(&path, seen, 1, &cancel).await.unwrap();
    second.write_all(b"bc").await.unwrap();
    second.flush().await.unwrap();
    drop(second);
    assert_eq!(fs::read(&path).unwrap(), b"abc");
    let before = Snapshot::read(&path).await.unwrap();
    fs::rename(&path, dir.path().join("earlier")).unwrap();
    fs::write(&path, b"foreign").unwrap();
    assert!(Snapshot::writer(&path, before, 0, &cancel).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"foreign");
    let current = Snapshot::read(&path).await.unwrap();
    drop(Snapshot::writer(&path, current, 0, &cancel).await.unwrap());
    assert_eq!(fs::metadata(path).unwrap().len(), 0);
}

#[tokio::test]
async fn r706_cancelled_private_staging_never_truncates_or_publishes_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("sample.part");
    let target = dir.path().join("current");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(Snapshot::writer(&part, None, 0, &cancel).await.is_err());
    assert!(!part.exists());
    fs::write(&part, b"abc").unwrap();
    fs::write(&target, b"older").unwrap();
    let seen = Snapshot::read(&part).await.unwrap();
    assert!(Snapshot::writer(&part, seen, 0, &cancel).await.is_err());
    assert_eq!(
        publish_verified_cancellable(&example(), &part, &target, Some(&cancel)).unwrap_err(),
        "CANCELLED"
    );
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    assert_eq!(fs::read(&target).unwrap(), b"older");
}

#[tokio::test]
async fn r706_staging_requires_a_complete_verified_file_and_preserves_an_installed_good_revision() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("current");
    let part = dir.path().join("sample.part");
    fs::write(&target, b"abc").unwrap();
    for rejected in [b"".as_slice(), b"a", b"abd", b"abcd"] {
        fs::write(&part, rejected).unwrap();
        assert!(publish_verified_cancellable(&example(), &part, &target, None).is_err());
        assert_eq!(fs::read(&part).unwrap(), rejected);
        assert_eq!(fs::read(&target).unwrap(), b"abc");
    }
    let previous = Snapshot::read(&target).await.unwrap();
    fs::write(&part, b"abc").unwrap();
    publish_verified_cancellable(&example(), &part, &target, None).unwrap();
    assert!(previous == Snapshot::read(&target).await.unwrap());
    assert!(!part.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn r706_changed_and_aliased_files_are_not_eligible_for_a_private_cache_copy() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("sample.part");
    fs::write(&part, b"abc").unwrap();
    let before = Snapshot::read(&part).await.unwrap().unwrap();
    fs::rename(&part, dir.path().join("first")).unwrap();
    fs::write(&part, b"abc").unwrap();
    let cancel = CancellationToken::new();
    assert!(replace_shared_partial(&example(), &part, &before, &cancel).is_err());
    let present = Snapshot::read(&part).await.unwrap().unwrap();
    replace_shared_partial(&example(), &part, &present, &cancel).unwrap();
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    assert!(Snapshot::read(&part).await.unwrap().unwrap() != present);
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&part, &link).unwrap();
    assert!(Snapshot::read(&link).await.is_err());
    let hard = dir.path().join("hard");
    fs::hard_link(&part, &hard).unwrap();
    assert!(Snapshot::read(&part).await.is_err());
    assert!(verify(&example(), &hard, None).is_err());
    assert_eq!(fs::read(&part).unwrap(), b"abc");
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "Hosted Linux only: real model-directory access and permissive launcher mask"]
async fn orchestration_native_voice_cache_publication_keeps_new_weights_private() {
    use std::os::unix::fs::MetadataExt;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let token = CancellationToken::new();
    let path = |n: &str| dir.path().join(n);
    let legacy = path("old.bin.part");
    fs::write(&legacy, b"abc").unwrap();
    assert_eq!(fs::metadata(&legacy).unwrap().mode() & 0o777, 0o664);
    let earlier = fs::File::open(&legacy).unwrap();
    let target = path("old.bin");
    publish_verified_cancellable(&example(), &legacy, &target, Some(&token)).unwrap();
    assert_eq!(fs::metadata(&target).unwrap().mode() & 0o777, 0o600);
    assert_ne!(
        earlier.metadata().unwrap().ino(),
        fs::metadata(&target).unwrap().ino()
    );
    assert_eq!(earlier.metadata().unwrap().mode() & 0o777, 0o664);
    assert_eq!(fs::read(&target).unwrap(), b"abc");

    let partial = path("fresh.bin.part");
    let mut fresh = Snapshot::writer(&partial, None, 0, &token).await.unwrap();
    fresh.write_all(b"ab").await.unwrap();
    fresh.flush().await.unwrap();
    drop(fresh);
    let existing = Snapshot::read(&partial).await.unwrap();
    let mut resumed = Snapshot::writer(&partial, existing, 2, &token)
        .await
        .unwrap();
    resumed.write_all(b"c").await.unwrap();
    resumed.flush().await.unwrap();
    drop(resumed);
    let complete = path("fresh.bin");
    publish_verified_cancellable(&example(), &partial, &complete, Some(&token)).unwrap();
    assert_eq!(fs::metadata(&complete).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::read(&complete).unwrap(), b"abc");

    let (mut input, scratch) = import(dir.path()).unwrap();
    input.write_all(b"abc").await.unwrap();
    input.flush().await.unwrap();
    drop(input);
    let imported = path("imported.bin");
    publish_verified_cancellable(&example(), &scratch, &imported, Some(&token)).unwrap();
    assert_eq!(fs::metadata(&imported).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::read(&imported).unwrap(), b"abc");
}

#[tokio::test]
async fn r706_successful_import_never_retires_the_chosen_source_or_a_different_paused_transfer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paused.bin.part");
    fs::write(&path, b"ab").unwrap();
    let selected = File::open(&path).await.unwrap();
    assert!(Snapshot::distinct_partial(&path, &selected).await.is_none());
    drop(selected);

    let other = dir.path().join("import.bin");
    fs::write(&other, b"abc").unwrap();
    let selected = File::open(&other).await.unwrap();
    let prior = Snapshot::distinct_partial(&path, &selected).await.unwrap();
    fs::rename(&path, dir.path().join("original")).unwrap();
    fs::write(&path, b"replacement").unwrap();
    prior.retire_partial(&path).await;
    assert_eq!(fs::read(&path).unwrap(), b"replacement");
    let valid = Snapshot::distinct_partial(&path, &selected).await.unwrap();
    valid.retire_partial(&path).await;
    assert!(!path.exists());
    assert_eq!(fs::read(&other).unwrap(), b"abc");
}
