//! Isolated sibling files and held metadata only. No actual clangd or Git.
use super::*;
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
};

fn names() -> Vec<String> {
    vec!["bridge.hpp".into(), "math.hpp".into()]
}
fn file(p: &Path, data: &str) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
        .unwrap();
    file.write_all(data.as_bytes()).unwrap();
}
fn directory() -> (tempfile::TempDir, PathBuf, Stamp) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let inner = root.join("src");
    fs::DirBuilder::new().mode(0o700).create(&inner).unwrap();
    file(&inner.join("test.cpp"), "int main() { return 0; }");
    file(&inner.join("bridge.hpp"), "int twice();");
    file(&inner.join("math.hpp"), "int total();");
    let source = Stamp::file(&open_log(&root, &inner.join("test.cpp")).unwrap()).unwrap();
    (tmp, root, source)
}

#[test]
fn r856_headers_must_be_two_to_eight_explicit_distinct_public_siblings() {
    let paths = slot("src/test.cpp", &names()).unwrap();
    assert_eq!(paths, ["src/bridge.hpp", "src/math.hpp"]);
    assert!(slot("test.cpp", &[]).is_err());
    assert!(slot("test.cpp", &names()[..1]).is_err());
    let valid = (0..8).map(|n| format!("item{n}.hpp")).collect::<Vec<_>>();
    assert_eq!(slot("test.cpp", &valid).unwrap().len(), 8);
    let mut extra = valid;
    extra.push("other.h".into());
    assert!(slot("test.cpp", &extra).is_err());
    for name in [
        "Bridge.hpp",
        "bridge.hpp",
        "src/a.h",
        "../file.hpp",
        "/other.h",
        "conf.h?",
        "a.cpp",
        "private_key.h",
        ".h",
        "-Iinc.h",
        "a%2eh",
        "password.hpp",
    ] {
        assert!(
            slot("src/test.cpp", &["bridge.hpp".into(), name.into()]).is_err(),
            "{name}"
        );
    }
}

#[test]
fn r856_header_set_loses_all_authority_on_replacement_alias_or_sibling_link() {
    let (_dir, root, source) = directory();
    let selected = slot("src/test.cpp", &names()).unwrap();
    let saved = stamps(&root, &source, &selected).unwrap();
    let target = root.join("src/math.hpp");
    let earlier = target.with_extension("previous");
    fs::rename(&target, &earlier).unwrap();
    file(&target, "int total();");
    assert!(stamps(&root, &source, &selected).unwrap() != saved);
    fs::remove_file(&target).unwrap();
    symlink(&earlier, &target).unwrap();
    assert!(stamps(&root, &source, &selected).is_err());
    fs::remove_file(&target).unwrap();
    fs::hard_link(&earlier, &target).unwrap();
    assert!(stamps(&root, &source, &selected).is_err());
    assert!(stamps(&root, &source, &[selected[0].clone(), selected[0].clone()]).is_err());
    let mut wrong = source.clone();
    wrong.device = wrong.device.wrapping_add(1);
    assert!(stamps(&root, &wrong, &selected).is_err());
}

#[test]
fn r856_header_preflight_counts_the_primary_and_refuses_oversized_members_before_read() {
    let (_dir, root, source) = directory();
    let selected = slot("src/test.cpp", &names()).unwrap();
    let mut too_large = source.clone();
    too_large.size = MAX_INPUT - 1;
    assert!(stamps(&root, &too_large, &selected).is_err());
    let opened = fs::OpenOptions::new()
        .write(true)
        .open(root.join("src/math.hpp"))
        .unwrap();
    opened.set_len(128 * 1024).unwrap();
    assert!(stamps(&root, &source, &selected).is_ok());
    opened.set_len(128 * 1024 + 1).unwrap();
    assert!(stamps(&root, &source, &selected).is_err());
}
