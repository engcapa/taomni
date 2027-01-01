//! No compiler, live process or Git is required for these invariants.
use super::*;

fn names(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| s.to_string()).collect()
}

fn query(line: u32) -> Query {
    serde_json::from_value(
        json!({"identifier":"total","position":{"line":line,"character":11},"dryRun":false}),
    )
    .unwrap()
}

#[test]
fn r1016_only_explicit_quote_directives_in_the_existing_language_subset_can_propose_a_name() {
    let source = b"#include \"near.hpp\"\r\n#include \"late.h\"\r\ninline int total();\r\n";
    let header = b"#pragma once\n#include \"nested.hpp\"\n";
    let q = query(2);
    for recipe in [Recipe::CppDefinition, Recipe::CppReferences] {
        assert_eq!(
            q.dependency_names(recipe, source, false).unwrap(),
            ["near.hpp", "late.h"]
        );
        assert_eq!(
            q.dependency_names(recipe, header, true).unwrap(),
            ["nested.hpp"]
        );
        assert!(
            q.dependency_names(recipe, b"inline int total();\n", true)
                .unwrap()
                .is_empty()
        );
    }
    assert!(
        q.dependency_names(Recipe::CppRenamePreview, source, false)
            .is_err()
    );
    assert!(q.dependency_names(Recipe::CHeaders, header, true).is_err());
    assert!(
        query(0)
            .dependency_names(Recipe::CppDefinition, source, false)
            .is_err()
    );
}

#[test]
fn r1016_discovery_rejects_path_resolution_macros_invisible_marks_hidden_directives_and_large_inputs()
 {
    let q = query(1);
    for prefix in [
        "#include \"../math.hpp\"",
        "#include \"src/math.hpp\"",
        "#include <math.hpp>",
        "#include NEXT",
        "#include \"math.hpp\" // extra",
        "#include \"math.hpp\"\r#include \"a.h\"",
        "# include \"math.hpp\"",
        "#include \"s\u{200b}afe.h\"",
        "#include \"private_key.h\"",
        "#include \"a.h\"\\",
        "#include_next \"a.h\"",
        "%:include \"a.h\"",
        "// #include \"fake.h\"",
    ] {
        let text = format!("{prefix}\ninline int total();\n");
        assert!(
            q.dependency_names(Recipe::CppDefinition, text.as_bytes(), false)
                .is_err(),
            "{prefix}"
        );
    }
    for suffix in [
        "\n#include \"a.h\"",
        " #if DEBUG",
        " _Pragma(\"unsafe\")",
        " __has_include(\"a.h\")",
        " \u{202e} ",
        " %:pragma",
        " ??/",
        " import module;",
        " asm(\"nop\");",
    ] {
        let text = format!("#pragma once\nint main();{suffix}");
        assert!(
            q.dependency_names(Recipe::CppReferences, text.as_bytes(), true)
                .is_err()
        );
    }
    for body in [
        vec![b'a'; 8193],
        vec![b'a'; 131073],
        vec![0xff],
        vec![b'\n'; 8193],
    ] {
        assert!(
            q.dependency_names(Recipe::CppDefinition, &body, true)
                .is_err()
        );
    }
}

#[test]
fn r1016_frontier_returns_one_exact_depth_first_sibling_and_no_unverified_descendant() {
    let source = "src/public.cpp";
    let mut queue = Pending::default();
    queue
        .add(source, 0, names(&["top.hpp", "second.hpp"]), 5)
        .unwrap();
    assert_eq!(queue.stack.last().unwrap().name, "top.hpp");
    assert_eq!(queue.expect("top.hpp", 0).unwrap().parent, 0);
    queue
        .add(source, 1, names(&["inner.h", "bottom.h"]), 5)
        .unwrap();
    assert!(queue.expect("inner.h", 1).is_ok());
    queue.add(source, 2, names(&["nested.h"]), 5).unwrap();
    assert!(queue.expect("nested.h", 2).is_ok());
    assert!(queue.expect("bottom.h", 1).is_ok());
    assert!(queue.expect("second.hpp", 0).is_ok());
    assert!(queue.expect("unlisted.h", 0).is_err());
    for (name, parent) in [
        ("Top.hpp", 0),
        ("top.hpp", 1),
        ("other.hpp", 0),
        ("../top.hpp", 0),
    ] {
        let mut queue = Pending::default();
        queue.add(source, 0, names(&["top.hpp"]), 1).unwrap();
        assert!(queue.expect(name, parent).is_err());
    }
}

#[test]
fn r1016_discovery_bounds_all_declared_edges_and_denies_reused_or_sensitive_names_before_lookup() {
    let source = "src/main.cpp";
    for cap in [0, 9, 255] {
        assert!(
            Pending::default()
                .add(source, 0, names(&["a.h"]), cap)
                .is_err()
        );
    }
    assert!(
        Pending::default()
            .add(source, 0, names(&["a.h", "b.h"]), 1)
            .is_err()
    );
    for name in [
        "a.h",
        "A.h",
        "b.hpp",
        "B.hpp",
        "token.h",
        "deadbeefdeadbeefdeadbeef.h",
        "authkey.h",
        "other/a.h",
        "secret.h",
        "../a.h",
        "x.hpp.cpp",
        "a.H",
        "a.b.h",
        "-include.h",
        "name.h?",
    ] {
        let mut q = Pending::default();
        q.add(source, 0, names(&["a.h", "b.hpp"]), 8).unwrap();
        assert!(q.expect("a.h", 0).is_ok());
        assert!(q.add(source, 1, vec![name.into()], 8).is_err(), "{name}");
    }
    let mut q = Pending::default();
    q.add(
        source,
        0,
        (1..=8).map(|i| format!("node{i}.h")).collect(),
        8,
    )
    .unwrap();
    assert!(q.expect("node1.h", 0).is_ok());
    assert!(q.add(source, 1, names(&["more.h"]), 8).is_err());
}

#[test]
fn r1016_preflight_identity_and_size_are_checked_before_reading_an_approved_member() {
    use std::{fs, io::Write, os::unix::fs::OpenOptionsExt};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let name = "entry.cpp";
    let file = root.join(name);
    let create = || {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .unwrap();
        out.write_all(b"int main();").unwrap();
    };
    create();
    let initial = member(&root, name, root.symlink_metadata().unwrap().dev()).unwrap();
    assert!(read_checked(&root, name, 0, Some(&initial)).is_ok());
    let mut shorter = initial.clone();
    shorter.size -= 1;
    assert!(read_checked(&root, name, 0, Some(&shorter)).is_err());
    fs::rename(&file, root.join("prior.cpp")).unwrap();
    create();
    assert!(read_checked(&root, name, 0, Some(&initial)).is_err());
    assert_eq!(&*read_file(&root, name, 0).unwrap().1, b"int main();");
}

fn rename_query(name: &str, dry: bool) -> Query {
    serde_json::from_value(json!({
        "identifier":"total","position":{"line":1,"character":11},
        "replacement":name,"dryRun":dry
    }))
    .unwrap()
}

#[test]
fn r1731_preview_binds_the_original_selection_and_replacement_before_proposing_names() {
    let source = b"#include \"math.hpp\"\ninline int total();\n";
    let q = rename_query("amount", true);
    assert_eq!(
        q.rename_selection().unwrap(),
        json!(["total", 1, 11, "amount", true])
    );
    assert_eq!(
        q.dependency_names(Recipe::CppRenamePreview, source, false)
            .unwrap(),
        ["math.hpp"]
    );
    for recipe in [
        Recipe::CppDefinition,
        Recipe::CppReferences,
        Recipe::CHeaders,
    ] {
        assert!(q.dependency_names(recipe, source, false).is_err());
    }
    for (new, dry) in [
        ("total", true),
        ("amount", false),
        ("class", true),
        ("privateKey", true),
        ("a/b", true),
    ] {
        let bad = rename_query(new, dry);
        assert!(
            bad.dependency_names(Recipe::CppRenamePreview, source, false)
                .is_err()
        );
    }
}

#[test]
fn r1732_discovery_rejects_colliding_identifiers_before_proposing_the_next_dependency() {
    let q = rename_query("amount", true);
    let recipe = Recipe::CppRenamePreview;
    let header = |bytes: &[u8]| q.dependency_names(recipe, bytes, true);
    assert_eq!(
        header(b"#pragma once\n#include \"next.h\"\ninline int amounts();\n").unwrap(),
        ["next.h"]
    );
    assert!(header(b"#include \"next.h\"\ninline int amount();\n").is_err());
    assert!(header(b"#include \"../next.h\"\n").is_err());
    assert!(header(b"#include <next.h>\n").is_err());
    assert!(
        q.dependency_names(
            recipe,
            b"#include \"next.h\"\ninline int total();\nint amount;\n",
            false
        )
        .is_err()
    );
}
