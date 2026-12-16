//! Private engine-capture temp path safety and cleanup helpers.

use crate::browser::download::engine;
use crate::runtime::paths::ProfilePaths;
use std::collections::HashSet;

fn profile() -> (tempfile::TempDir, ProfilePaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    (dir, paths)
}

#[test]
fn transfer_ids_are_opaque_and_reject_path_text() {
    for id in [
        "auth-transfer-0001",
        "550e8400-e29b-41d4-a716-446655440000",
        "one_time_URL-1",
    ] {
        assert!(engine::valid_transfer_id(id), "{id}");
        let path = engine::engine_temp_file(&(profile().1), id).unwrap();
        let text = path.to_string_lossy();
        assert!(
            text.contains("/browser/private/downloads/engine/"),
            "{text}"
        );
        assert!(text.ends_with(&format!("{id}.part")), "{text}");
    }
    for id in [
        "",
        "short",
        "../../etc/passwd",
        "https://example.org/file.bin",
        "a/b",
        "a b",
        "a?b",
        "x".repeat(65).as_str(),
        "token=secret&user=1",
    ] {
        assert!(!engine::valid_transfer_id(id), "{id}");
        assert!(
            engine::engine_temp_file(&(profile().1), id).is_none(),
            "{id}"
        );
    }
}

#[test]
fn temp_lifecycle_is_profile_private_and_prunes_only_unreferenced_files() {
    let (_dir, paths) = profile();
    let dir = engine::engine_dir(&paths);
    assert!(
        !dir.exists(),
        "no engine directory before the first capture"
    );
    let first = engine::prepare_engine_temp(&paths, "capture-one").unwrap();
    let second = engine::prepare_engine_temp(&paths, "capture-two").unwrap();
    std::fs::write(&first, b"one").unwrap();
    std::fs::write(&second, b"two").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "engine temp dir must be owner-only");
    }
    assert_eq!(engine::engine_temp_len(&paths, "capture-one"), Some(3));
    assert!(engine::discard_engine_temp(&paths, "capture-one"));
    assert_eq!(engine::engine_temp_len(&paths, "capture-one"), None);
    assert!(!engine::discard_engine_temp(&paths, "capture-one"));

    let keep = HashSet::from(["capture-two".to_string()]);
    let removed = engine::prune_engine_temps(&paths, &keep);
    assert_eq!(removed, 0, "referenced capture is kept");
    assert_eq!(engine::engine_temp_len(&paths, "capture-two"), Some(3));
    let removed = engine::prune_engine_temps(&paths, &HashSet::new());
    assert_eq!(removed, 1);
    assert!(engine::engine_temp_len(&paths, "capture-two").is_none());

    // A symlink at a temp name is never treated as a capture file.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = _dir.path().join("outside.txt");
        std::fs::write(&outside, b"keep").unwrap();
        let link = dir.join("link-capture.part");
        symlink(&outside, &link).unwrap();
        assert_eq!(engine::engine_temp_len(&paths, "link-capture"), None);
        assert!(!engine::discard_engine_temp(&paths, "link-capture"));
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    }
}
