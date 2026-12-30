//! Bounded in-memory buffers and recorded LSP result shapes only.
use super::*;
type Copy = (String, Zeroizing<Vec<u8>>);
const SOURCE: &str = "#include \"bridge.hpp\"\nint main() { return total() + total(); }\n";
const FIRST: &str =
    "#pragma once\n#include \"math.hpp\"\ninline int twice() { return total() * 2; }\n";
const LAST: &str = "#pragma once\ninline int total() { return 7; }\n";
const MATH: &str = "file:///review/math.hpp";
const BRIDGE: &str = "file:///review/bridge.hpp";
fn file(name: &str, data: &str) -> Copy {
    (name.into(), Zeroizing::new(data.as_bytes().to_vec()))
}
fn pair() -> Vec<Copy> {
    vec![file("bridge.hpp", FIRST), file("math.hpp", LAST)]
}
fn query() -> Query {
    serde_json::from_value(
        json!({"identifier":"total","dryRun":false,"position":{"line":1,"character":20}}),
    )
    .unwrap()
}
fn at(uri: &str, line: u32, col: u32) -> Value {
    json!({"uri":uri,"range":{"start":{"line":line,"character":col},"end":{"line":line,"character":col+5}}})
}
fn valid(data: &[Copy]) -> bool {
    query()
        .verify_headers(Recipe::CppDefinition, SOURCE.as_bytes(), data)
        .is_ok()
}

#[test]
fn r856_nested_inputs_and_separate_direct_includes_have_an_exact_numbered_parent_order() {
    let mut graph = pair();
    let mut q = query();
    assert_eq!(
        q.verify_headers(Recipe::CppReferences, SOURCE.as_bytes(), &graph)
            .unwrap(),
        [0, 1]
    );
    let text = "#include \"bridge.hpp\"\n#include \"left.h\"\nint main() { return total(); }\n";
    graph.push(file(
        "left.h",
        "#include \"leaf.h\"\ninline int one() { return total(); }\n",
    ));
    graph.push(file("leaf.h", "inline int leaf() { return 1; }\n"));
    assert!(
        q.verify_headers(Recipe::CppReferences, text.as_bytes(), &graph)
            .is_err()
    );
    q.position.line = 2;
    assert_eq!(
        q.verify_headers(Recipe::CppReferences, text.as_bytes(), &graph)
            .unwrap(),
        [0, 1, 0, 3]
    );
    let crlf = text.replace('\n', "\r\n");
    assert_eq!(
        q.verify_headers(Recipe::CppDefinition, crlf.as_bytes(), &graph)
            .unwrap(),
        [0, 1, 0, 3]
    );
    graph.swap(1, 2);
    assert!(
        q.verify_headers(Recipe::CppReferences, text.as_bytes(), &graph)
            .is_err()
    );
    assert!(
        q.verify_headers(Recipe::CppRenamePreview, text.as_bytes(), &pair())
            .is_err()
    );
}

#[test]
fn r856_no_discovery_duplicate_member_backedge_inactive_operand_flag_or_repeated_identity_is_accepted()
 {
    assert!(!valid(&[]));
    assert!(!valid(&pair()[..1]));
    for directive in [
        "#include_next \"math.hpp\"",
        "#include <math.hpp>",
        "# include \"math.hpp\"",
        "#include \"../math.hpp\"",
        "#include \"other.hpp\"",
        "#include \"Math.hpp\"",
        "#include \"math.hpp\" // trailing",
        "#include \"math.hpp\"\n#include \"math.hpp\"",
        "#include \"bridge.hpp\"",
        "#include \"math.hpp\"\n#warning unsafe",
        "#include \"math.hpp\"\n_Pragma(\"anything\")",
        "#include \"math.hpp\"\nimport other;",
        "#include \"math.hpp\"\n__has_include(\"elsewhere\")",
        "#include \"math.hpp\"\n%:include <hidden>",
        "#include \"math.hpp\"\n??=include \"unseen\"",
        "#include \"math.hpp\"\n\\\n#include \"other\"",
        "#include \"math.hpp\"\nasm(\"nop\");",
        "#include \"math.hpp\"\nmodule other;",
    ] {
        let graph = [
            file("bridge.hpp", &format!("{directive}\n")),
            file("math.hpp", LAST),
        ];
        assert!(!valid(&graph), "{directive}");
    }
    for second in [
        FIRST,
        "#include \"bridge.hpp\"\nint total();\n",
        "#include \"math.hpp\"\n",
        "-----BEGIN PRIVATE KEY-----",
        "int a\u{200b}b;",
    ] {
        assert!(!valid(&[
            file("bridge.hpp", FIRST),
            file("math.hpp", second)
        ]));
    }
    for extra in [
        file("unselected.h", "int unused;\n"),
        file("MATH.hpp", "int duplicate;\n"),
        file("math.hpp", LAST),
    ] {
        let mut graph = pair();
        graph.push(extra);
        assert!(!valid(&graph));
    }
    let graph = [
        file("bridge.hpp", "#include \"alpha.h\"\n#include \"beta.h\"\n"),
        file("alpha.h", LAST),
        file("beta.h", LAST),
    ];
    assert!(!valid(&graph));
}

fn graph(n: usize) -> Vec<Copy> {
    let name = |index| {
        if index == 0 {
            "bridge.hpp".to_owned()
        } else {
            format!("node{index}.hpp")
        }
    };
    (0..n)
        .map(|i| {
            let code = if i + 1 < n {
                format!("#include \"{}\"\n", name(i + 1))
            } else {
                LAST.to_owned()
            };
            file(&name(i), &code)
        })
        .collect()
}

#[test]
fn r856_translation_unit_enforces_the_file_and_byte_caps_before_decoding_any_result() {
    let mut full = graph(8);
    assert!(valid(&full));
    assert!(!valid(&graph(9)));
    let bytes = SOURCE.len() + full.iter().map(|f| f.1.len()).sum::<usize>();
    let delta = MAX_BYTES - bytes;
    // Add only benign whitespace in bounded lines.
    for (i, (_, data)) in full.iter_mut().enumerate() {
        let n = delta / 8 + usize::from(i < delta % 8);
        for j in 0..n {
            data.push(if j % 256 == 0 { b'\n' } else { b' ' });
        }
    }
    assert!(valid(&full));
    full.last_mut().unwrap().1.push(b' ');
    assert!(!valid(&full));
    for invalid in [
        vec![0xff],
        vec![b'x'; 8193],
        vec![b'\n'; 8193],
        vec![b'x'; 128 * 1024 + 1],
        vec![],
    ] {
        let mut files = pair();
        files[1].1 = Zeroizing::new(invalid);
        assert!(!valid(&files));
    }
}

#[test]
fn r856_the_unique_definition_and_references_use_file_specific_utf16_coordinates_and_empty_groups()
{
    let files = pair();
    let q = query();
    let def = at(MATH, 1, 11);
    let start = FIRST.lines().nth(2).unwrap().find("total").unwrap() as u32;
    let data = json!([at(BRIDGE, 2, start), at(URI, 1, 30), at(URI, 1, 20)]);
    let ans = q
        .parse_headers(
            Recipe::CppReferences,
            SOURCE.as_bytes(),
            &files,
            &json!([def.clone()]),
            Some(&data),
            "owner".into(),
        )
        .unwrap();
    assert!(ans.paired.is_none());
    let set = ans.headers.as_ref().unwrap();
    assert_eq!(set.ordinal, 2);
    assert_eq!(set.references[0].len(), 1);
    assert!(set.references[1].is_empty());
    assert_eq!(ans.ranges[0].start.character, 20);
    let hashes = set.hashes.iter().map(String::as_str).collect::<Vec<_>>();
    let result = set.response(&ans, &q, "primary", &hashes, "id").unwrap();
    assert_eq!(result["view"], "publicHeaders");
    assert_eq!(
        result["headerDefinition"],
        json!({"ordinal":2,"range":def["range"]})
    );
    assert_eq!(result["references"]["headers"][1], json!([]));
    assert!(
        set.response(&ans, &q, "primary", &[hashes[1], hashes[0]], "id")
            .is_err()
    );
    for hidden in [
        "file:///",
        "math.hpp",
        "bridge.hpp",
        "/review/",
        "return 7",
        "twice",
        "command",
        "argv",
    ] {
        assert!(!result.to_string().contains(hidden));
    }
    let line = "/* 一𝄞 */ inline int total() { return 7; }";
    let pos = line.split("total").next().unwrap().encode_utf16().count() as u32;
    let mut unicode = pair();
    unicode[1] = file("math.hpp", line);
    assert!(
        q.parse_headers(
            Recipe::CppDefinition,
            SOURCE.as_bytes(),
            &unicode,
            &at(MATH, 0, pos),
            None,
            "d".into()
        )
        .is_ok()
    );
    assert!(
        q.parse_headers(
            Recipe::CppDefinition,
            SOURCE.as_bytes(),
            &unicode,
            &at(MATH, 0, pos - 1),
            None,
            "d".into()
        )
        .is_err()
    );
}

#[test]
fn r856_wrong_file_malformed_uri_duplicates_and_missing_selected_references_remain_denied() {
    let files = pair();
    let q = query();
    for address in [
        URI,
        "file:///review/MATH.hpp",
        "file:///review/./math.hpp",
        "file:///review/unseen.hpp",
        "file:///review/math%2Ehpp",
        "file:///review/math.hpp#x",
        "file://host/review/math.hpp",
        "header",
    ] {
        assert!(
            q.confirm_set_definition(&files, &at(address, 1, 11))
                .is_err(),
            "{address}"
        );
    }
    let def = at(MATH, 1, 11);
    let mut extra = def.clone();
    extra["uriAlias"] = json!(MATH);
    for issue in [
        json!(null),
        json!([]),
        json!([def.clone(), def.clone()]),
        extra,
        at(MATH, 0, 8),
        at(BRIDGE, 1, 11),
    ] {
        assert!(q.confirm_set_definition(&files, &issue).is_err());
    }
    let selected = at(URI, 1, 20);
    for refs in [
        json!([]),
        json!([def]),
        json!([selected, selected]),
        json!([selected, at(URI, 1, 21)]),
        json!([selected, at(BRIDGE, 0, 10)]),
        json!([selected, at("file:///review/unselected.h", 1, 11)]),
        json!([[selected]]),
        json!(vec![selected.clone(); 129]),
    ] {
        assert!(
            q.parse_headers(
                Recipe::CppReferences,
                SOURCE.as_bytes(),
                &files,
                &def,
                Some(&refs),
                "d".into()
            )
            .is_err()
        );
    }
    assert!(
        q.parse_headers(
            Recipe::CppDefinition,
            SOURCE.as_bytes(),
            &files,
            &def,
            Some(&json!([selected])),
            "d".into()
        )
        .is_err()
    );
}

#[test]
fn r856_the_128_result_cap_is_global_across_source_and_all_public_headers() {
    let q = query();
    let mut files = pair();
    let extra = "inline int f() { return total(); }\n";
    let header = format!("#include \"math.hpp\"\n{}", extra.repeat(128));
    files[0] = file("bridge.hpp", &header);
    let col = extra.find("total").unwrap() as u32;
    let mut list = (1..=127)
        .map(|line| at(BRIDGE, line, col))
        .collect::<Vec<_>>();
    list.push(at(URI, 1, 20));
    let parse = |rows: &[Value]| {
        q.parse_headers(
            Recipe::CppReferences,
            SOURCE.as_bytes(),
            &files,
            &at(MATH, 1, 11),
            Some(&json!(rows)),
            "d".into(),
        )
    };
    assert!(parse(&list).is_ok());
    list.push(at(BRIDGE, 128, col));
    assert!(parse(&list).is_err());
}
