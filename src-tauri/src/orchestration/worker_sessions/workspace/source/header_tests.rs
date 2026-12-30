//! Only synthetic private inputs. No Git, external compiler or ACL probe.
use super::*;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
};

fn file(p: &Path, bytes: &[u8]) {
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
        .unwrap();
    out.write_all(bytes).unwrap();
}

#[test]
fn r776_header_sibling_scope_never_accepts_an_absolute_nested_hidden_or_compiler_path() {
    assert_eq!(path("source.cpp", "core.hpp").unwrap(), "core.hpp");
    assert_eq!(path("src/unit.cpp", "core.h").unwrap(), "src/core.h");
    for raw in [
        "",
        "./a.h",
        "/sys/a.h",
        "-Ia.h",
        "a/other.h",
        "..\\a.hpp",
        "a.hh",
        "a.hpp#",
        "module.modulemap",
        "compile_commands.json",
        "other.cpp",
        ".clangd",
        "foo bar.hpp",
        "a..b.h",
        "a.h/",
        "0.h",
        "a$HOME.hpp",
        "c:config.h",
        "ghp_value.h",
        "credentials.h",
        "private-key.hpp",
        "GHS_value.h",
        "文件.hpp",
    ] {
        assert!(path("src/a.cpp", raw).is_err(), "{raw}");
    }
    assert!(path("src/a.cpp", &format!("{}.hpp", "x".repeat(65))).is_err());
    assert!(path(&format!("{}/src.cpp", "x".repeat(507)), "core.h").is_err());
}

#[test]
fn r776_header_source_guard_requires_one_regular_owner_file_and_rejects_same_byte_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("sealed");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .unwrap();
    let src = root.join("src");
    std::fs::DirBuilder::new().mode(0o700).create(&src).unwrap();
    let target = src.join("public.hpp");
    let data = b"inline int total(){return 7;}\n";
    file(&target, data);
    let dev = root.metadata().unwrap().dev();
    let original = member(&root, "src/public.hpp", dev).unwrap();
    let checked = parents(&root, "src/source.cpp", dev).unwrap();
    assert_eq!(checked.len(), 2);
    assert!(member(&root, "src/public.hpp", dev.wrapping_add(1)).is_err());
    let alias = src.join("alias.hpp");
    std::fs::hard_link(&target, &alias).unwrap();
    assert!(member(&root, "src/public.hpp", dev).is_err());
    std::fs::remove_file(alias).unwrap();
    let prior = root.join("prior");
    std::fs::rename(&target, &prior).unwrap();
    file(&target, data);
    assert!(member(&root, "src/public.hpp", dev).unwrap() != original);
    symlink(&target, src.join("linked.h")).unwrap();
    symlink(&src, root.join("other")).unwrap();
    assert!(member(&root, "src/linked.h", dev).is_err());
    assert!(member(&root, "other/public.hpp", dev).is_err());
    assert!(parents(&root, "other/source.cpp", dev).is_err());
    file(&src.join("large.hpp"), &vec![b'a'; 128 * 1024 + 1]);
    assert!(member(&root, "src/large.hpp", dev).is_err());
}
