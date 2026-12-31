use super::*;

#[test]
fn r1201_macos_companion_stays_in_the_original_application_after_a_move() {
    for base in [
        "/Applications/Taomni.app",
        "/Users/person/工作 应用/Renamed.app",
    ] {
        let cli = Path::new(base).join("Contents/MacOS/taomni-cli");
        assert_eq!(app_directory(&cli).unwrap(), Path::new(base));
    }
    for path in [
        "Taomni.app/Contents/MacOS/taomni-cli",
        "/tmp/not-an-app/Contents/MacOS/taomni-cli",
        "/Applications/.app/Contents/MacOS/taomni-cli",
        "/Applications/Taomni.app/Contents/Helpers/taomni-cli",
        "/Applications/Taomni.app/Contents/MacOS/other",
        "/Applications/Taomni.app/Contents/MacOS/taomni-cli.exe",
    ] {
        assert!(app_directory(Path::new(path)).is_err(), "{path}");
    }
}

#[test]
fn r1201_macos_rejects_unknown_execution_conditions_and_never_persists_a_translocated_path() {
    let path = Path::new("/Applications/Taomni.app/Contents/MacOS/taomni-cli");
    assert!(!temporary(path, true, false, false).unwrap());
    for readonly in [true, false] {
        assert!(temporary(path, false, false, readonly).is_err());
        assert!(temporary(path, true, true, readonly).is_err());
        let transient =
            Path::new("/private/tmp/AppTranslocation/token/d/Taomni.app/Contents/MacOS/taomni-cli");
        assert!(temporary(transient, true, false, readonly).unwrap());
    }
    assert!(temporary(path, true, false, true).unwrap());
}

#[test]
fn r1201_macos_bundle_and_sibling_require_private_write_access_and_a_bounded_file() {
    for uid in [0, 501] {
        assert!(permitted(0o755, uid, 501, None));
        for size in [1, MAX] {
            assert!(permitted(0o755, uid, 501, Some((size, 1))));
        }
        for pair in [(0, 1), (1, 0), (1, 2), (MAX + 1, 1)] {
            assert!(!permitted(0o755, uid, 501, Some(pair)));
        }
        for mode in [0o777, 0o775, 0o757] {
            assert!(!permitted(mode, uid, 501, None));
            assert!(!permitted(mode, uid, 501, Some((123, 1))));
        }
        for mode in [0o644, 0o4755, 0o2755] {
            assert!(!permitted(mode, uid, 501, Some((123, 1))));
        }
    }
    assert!(!permitted(0o755, 502, 501, None));
    assert!(!permitted(0o755, 502, 501, Some((123, 1))));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Hosted only. Requires a native macOS companion and a local volume."]
fn hosted_macos_moved_cli_requires_new_consent_and_rejects_a_substituted_member() {
    use super::super::super::{install_user_shim, payload, runnable_cli, uninstall_user_shim};
    use super::super::{inspect, review};
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
    };
    let source = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").expect("macOS companion"));
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let profile = root.join("bin");
    let app = root.join("Taomni.app");
    let contents = app.join("Contents");
    let bin = contents.join("MacOS");
    fs::create_dir_all(&bin).unwrap();
    for dir in [&app, &contents, &bin] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let initial_path = bin.join("taomni-cli");
    fs::copy(&source, &initial_path).unwrap();
    fs::set_permissions(&initial_path, fs::Permissions::from_mode(0o755)).unwrap();
    let cli = runnable_cli(&bin.join("taomni")).unwrap();
    let original = || review(&profile, Some(&cli), "g", 1, inspect(&cli.path));
    let expected = hex::encode(Sha256::digest(fs::read(&source).unwrap()));
    let result = payload::measure(original(), || Ok(()), original).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap()["artifact"]["sha256"],
        expected
    );
    let shim = install_user_shim(&profile, &cli.path).unwrap();
    let approved = original();
    assert_eq!(approved.state, "installed");
    let moved = root.join("工具 新目录.app");
    fs::rename(&app, &moved).unwrap();
    let next = runnable_cli(&moved.join("Contents/MacOS/taomni")).unwrap();
    let current = || review(&profile, Some(&next), "g", 1, inspect(&next.path));
    assert_eq!(current().state, "stale");
    assert_ne!(current().revision, approved.revision);
    assert!(payload::measure(approved, || Ok(()), current).is_err());
    assert!(uninstall_user_shim(&shim).unwrap());
    assert_eq!(current().state, "available");
    let replacement = install_user_shim(&profile, &next.path).unwrap();
    assert_eq!(current().state, "installed");
    assert!(uninstall_user_shim(&replacement).unwrap());
    let prior = current();
    let original_file = root.join("original");
    fs::rename(&next.path, &original_file).unwrap();
    symlink(&original_file, &next.path).unwrap();
    assert_eq!(current().execution_issue, Some("macFile"));
    assert!(payload::measure(prior, || Ok(()), current).is_err());
    assert!(!shim.exists());
}
