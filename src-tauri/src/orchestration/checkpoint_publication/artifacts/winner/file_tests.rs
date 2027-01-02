use super::*;

fn row(path: &str, status: &str, width: usize) -> String {
    let (from, prior, to, next) = match status {
        "A" => ("000000", "0", "100644", "b"),
        "D" => ("100644", "a", "000000", "0"),
        "M" => ("100644", "a", "100644", "b"),
        _ => unreachable!(),
    };
    format!(
        ":{from} {to} {} {} {status}\0{path}\0",
        prior.repeat(width),
        next.repeat(width)
    )
}

#[test]
fn r2831_reconstruct_full_versions_for_both_object_formats_including_empty_files() {
    for width in [40, 64] {
        let raw = [
            row("src/new.rs", "A", width),
            row("old.md", "D", width),
            row("lib/x.ts", "M", width),
        ]
        .concat();
        let mut ids = Vec::new();
        let files = inspect(raw.as_bytes(), width, 1, |id, cap| {
            assert_eq!(cap, SIDE);
            ids.push(id.to_owned());
            Ok(if id.starts_with('a') {
                "原始\r\n".as_bytes().to_owned()
            } else {
                vec![]
            })
        })
        .unwrap();
        assert_eq!(ids, ["b", "a", "a", "b"].map(|c| c.repeat(width)));
        assert_eq!(
            serde_json::to_value(files).unwrap(),
            json!([
                {"path":"src/new.rs","before":null,"after":""},
                {"path":"old.md","before":"原始\r\n","after":null},
                {"path":"lib/x.ts","before":"原始\r\n","after":""}
            ])
        );
    }
}

#[test]
fn r2831_reject_entire_unsupported_or_ambiguous_plan_before_blob_access() {
    let first = row("src/file.rs", "A", 40);
    let mut cases = vec![
        String::new(),
        (0..=FILES)
            .map(|i| row(&format!("f{i}.md"), "M", 40))
            .collect::<String>(),
    ];
    for path in [
        "SRC/File.rs",
        "x/.env/ok.rs",
        "credentials/main.rs",
        "foo.js/other",
        "build.rs",
        "vendor/x.md",
        "AUX.md",
        "lpt5/file.py",
        "a/b\u{202e}.ts",
        "a/other\nname.rs",
        "a/other\\file.ts",
        "x/secret.key",
    ] {
        cases.push(format!("{first}{}", row(path, "M", 40)));
    }
    for mode in ["100755", "160000", "120000"] {
        cases.push(format!(
            "{first}{}",
            row("second.txt", "A", 40).replace("100644", mode)
        ));
    }
    for raw in cases {
        assert!(
            inspect(raw.as_bytes(), 40, 1, |_, _| panic!(
                "read before validation"
            ))
            .is_err()
        );
    }
}

#[test]
fn r2832_a_restricted_or_unavailable_second_version_prevents_a_partial_reply() {
    let raw = row("file.md", "M", 40);
    for hidden in [
        b"a\0b".to_vec(),
        vec![0xff],
        b"private\rvisible".to_vec(),
        "a\u{2068}b".as_bytes().to_vec(),
        "zero\u{200b}width".as_bytes().to_vec(),
        b"api_key=not-a-real-key".to_vec(),
        b"same".to_vec(),
        vec![b'x'; SIDE + 1],
    ] {
        assert!(
            inspect(raw.as_bytes(), 40, 1, |id, _| {
                Ok(if id.starts_with('a') {
                    b"same".to_vec()
                } else {
                    hidden.clone()
                })
            })
            .is_err()
        );
    }
    assert!(inspect(raw.as_bytes(), 40, 1, |_, _| Err(changed())).is_err());
}

#[test]
fn r2832_enforce_the_combined_budget_at_the_blob_boundary() {
    let raw = (0..5)
        .map(|i| row(&format!("f{i}.md"), "A", 40))
        .collect::<String>();
    let mut caps = Vec::new();
    assert!(
        inspect(raw.as_bytes(), 40, 1, |_, cap| {
            caps.push(cap);
            Ok(vec![b'x'; SIDE])
        })
        .is_err()
    );
    assert_eq!(caps, [SIDE, SIDE, SIDE, SIDE, 0]);
}

#[test]
fn r2866_refuse_ambiguous_components_in_either_order_before_reading_any_blob() {
    for width in [40, 64] {
        for (old, new) in [
            ("src/entry.ts", "src/entry.ts/main.ts"),
            ("src/head.rs/lib.rs", "src/head.rs"),
            ("src/out.md", "src/OUT.md/note.txt"),
            ("src/v1/one.txt", "src/V1/two.txt"),
            ("source/lib.rs", "Source/readme.md"),
        ] {
            let entries = [row(old, "D", width), row(new, "A", width)];
            for order in [[0, 1], [1, 0]] {
                let raw = order.map(|index| entries[index].as_str()).concat();
                let mut reads = 0;
                let result = inspect(raw.as_bytes(), width, 1, |_, _| {
                    reads += 1;
                    Ok(b"text".to_vec())
                });
                assert!(result.is_err(), "accepted {old} and {new}");
                assert_eq!(reads, 0);
            }
        }
    }
}

#[test]
fn r2867_exact_shared_directories_and_unrelated_prefixes_remain_reviewable() {
    let raw = [
        "src/case.md/one.txt",
        "src/case.md/two.txt",
        "src/case.md2/note.txt",
        "src/case.md2/lib.rs",
        "other/CASE.md",
    ]
    .map(|name| row(name, "A", 40))
    .concat();
    let result = inspect(raw.as_bytes(), 40, 1, |_, _| Ok(Vec::new())).unwrap();
    assert_eq!(result.len(), 5);
}
