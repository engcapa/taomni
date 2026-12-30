use std::path::Path;

// Preserve the exact history selection shared by listing and rotation.
// A separate commit receipt is never a selectable archive.
pub(super) fn archive(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "taobak" || ext == "zip")
}

pub(super) fn item(name: &str) -> Option<&str> {
    let path = Path::new(name);
    if path.file_name()?.to_str()? != name || !archive(path) || name.contains('\0') {
        return None;
    }
    #[cfg(windows)]
    if name.contains(':') {
        return None;
    }
    Some(name)
}

#[test]
fn r711_only_exact_history_archive_names_can_be_removed_as_backup_items() {
    for name in [
        "legacy.taobak",
        "legacy.zip",
        "旧版本 1.2.3.zip",
        "Mixed.Case.taobak",
        "my.file.sha256.zip",
        "taomni_backup_20260901_120000.taobak",
    ] {
        assert!(archive(Path::new(name)));
        assert_eq!(item(name), Some(name));
    }
    // Keep existing case-sensitive listing and rotation semantics.
    for name in [
        "",
        "file.TAOBAK",
        "test.Zip",
        "export.bak",
        ".taobak",
        "notes.db",
        "agent-commit-1aa8a656-42f7-4cd1-bfff-175efe93ad05.sha256",
        "agent-stage-1aa8a656-42f7-4cd1-bfff-175efe93ad05.sha256",
        "agent-stage-tail-1aa8a656-42f7-4cd1-bfff-175efe93ad05-1.sha256",
        "agent-stage-tail-1aa8a656-42f7-4cd1-bfff-175efe93ad05-2.sha256",
        "file.zip.sha256",
    ] {
        assert!(!archive(Path::new(name)));
        assert!(item(name).is_none());
    }
    for name in [
        "../other.zip",
        "folder/other.zip",
        "./file.taobak",
        "/file.zip",
        "agent.sha256\0file.zip",
    ] {
        assert!(item(name).is_none());
    }
    #[cfg(windows)]
    for name in [
        r".\file.zip",
        "file.sha256:other.taobak",
        r"C:\profile\legacy.zip",
    ] {
        assert!(item(name).is_none());
    }
}
