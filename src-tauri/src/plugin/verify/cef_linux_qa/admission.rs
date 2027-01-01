//! Additional admission checks for the isolated, pinned CEF QA runtime.
//! Only inspect a tree that has already passed ordinary package verification.

use super::*;

type Check = Result<(), &'static str>;

const RESOURCES: [&str; 8] = [
    "LICENSE.txt",
    "CREDITS.html",
    "README.txt",
    "resources.pak",
    "icudtl.dat",
    "v8_context_snapshot.bin",
    "locales/en-US.pak",
    "locales/zh-CN.pak",
];

fn check_file(root: &Path, relative: &str, item: &Value, hashes: &TreeDigests) -> Check {
    // Only open paths that the ZIP verifier admitted. No path from the
    // inventory is trusted by itself.
    let digest = hashes.get(relative).ok_or("missing-file")?;
    let path = root.join(relative);
    let info = fs::symlink_metadata(&path).map_err(|_| "file-metadata")?;
    require_file(&info).map_err(|_| "file-type")?;
    let executable = matches!(relative, HOST | CLIENT);
    if info.mode() & 0o7777 != if executable { 0o700 } else { 0o600 } {
        return Err("file-mode");
    }
    if IMAGES.contains(&relative) {
        let mut header = [0; 64];
        File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .map_err(|_| "image-header")?;
        if !image_is_x64(&header) {
            return Err("image-architecture");
        }
    }
    if Some(digest.as_str()) != item["sha256"].as_str()
        || Some(info.len()) != item["bytes"].as_u64()
    {
        return Err("file-content");
    }
    Ok(())
}

pub(super) fn check(root: &Path, hashes: &TreeDigests, expected_hash: &str) -> Check {
    if hashes.get(INVENTORY).map(String::as_str) != Some(expected_hash) {
        return Err("inventory-digest");
    }
    let path = root.join(INVENTORY);
    let info = fs::symlink_metadata(&path).map_err(|_| "inventory-metadata")?;
    require_file(&info).map_err(|_| "inventory-type")?;
    if info.len() >= 1024 * 1024 {
        return Err("inventory-size");
    }
    let data: Value = serde_json::from_slice(&fs::read(path).map_err(|_| "inventory-read")?)
        .map_err(|_| "inventory-json")?;
    if data["format"] != "linux-cef-qa-v1"
        || data["platform"] != PLATFORM
        || data["api"] != 15800
        || data["apiHash"] != "8897ebe542a667ae7611766e9f5be0d6d3d4d471"
    {
        return Err("runtime-api");
    }
    let files = data["files"].as_object().ok_or("inventory-files")?;
    if files.len() != 234
        || files.contains_key("chrome-sandbox")
        || RESOURCES.iter().any(|name| !files.contains_key(*name))
        || IMAGES
            .iter()
            .any(|name| !files.contains_key(&name["runtime/".len()..]))
    {
        return Err("inventory-layout");
    }
    for (name, item) in files {
        check_file(root, &format!("runtime/{name}"), item, hashes)?;
    }
    if hashes.len() != files.len() + 3 {
        return Err("extra-file");
    }
    Ok(())
}

#[test]
fn missing_or_unpinned_inventory_is_rejected_before_reading_a_path() {
    let mut files = TreeDigests::default();
    let parent = tempfile::tempdir().unwrap();
    for digest in [None, Some("unreviewed")] {
        if let Some(value) = digest {
            files.insert(INVENTORY.into(), value.into());
        }
        assert_eq!(
            check(parent.path(), &files, "reviewed"),
            Err("inventory-digest")
        );
    }
}
