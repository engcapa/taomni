//! Pure translation-unit and range checks. No compiler invocation.
use super::*;
const HEADER: &[u8] = b"#pragma once\ninline int total() { return 7; }\n";
const SOURCE: &[u8] = b"#include \"math.hpp\"\nint main() { return total() + total(); }\n";
const REMOTE: &str = "file:///review/math.hpp";
fn query() -> Query {
    serde_json::from_value(
        json!({"position":{"line":1,"character":20},"identifier":"total","dryRun":false}),
    )
    .unwrap()
}
fn point(uri: &str, n: u32) -> Value {
    json!({"uri":uri,"range":{"start":{"line":1,"character":n},"end":{"line":1,"character":n+5}}})
}

#[test]
fn r776_header_selection_rejects_implicit_includes_imports_alternate_tokens_and_nonpublic_code() {
    let accepted = |source: &[u8], name: &str, data: &[u8]| {
        query()
            .verify_pair(Recipe::CppDefinition, source, name, data)
            .is_ok()
    };
    assert!(accepted(SOURCE, "math.hpp", HEADER));
    let crlf = String::from_utf8(SOURCE.to_vec())
        .unwrap()
        .replace('\n', "\r\n");
    assert!(accepted(crlf.as_bytes(), "math.hpp", HEADER));
    assert!(
        query()
            .verify_pair(Recipe::CppRenamePreview, SOURCE, "math.hpp", HEADER)
            .is_err()
    );
    for name in [
        "../math.hpp",
        "math.hpp/other.h",
        "math",
        "math.cpp",
        "math.HPP",
        "debug.hpp",
        "-Ifoo.h",
        "s.h?path",
        "math%20.h",
        ".hidden.h",
        "math.h.h",
        "ghp_token.hpp",
    ] {
        assert!(!accepted(SOURCE, name, HEADER), "{name}");
    }
    for extra in [
        "#include \"private.h\"\n",
        "#include_next <other>\n",
        "%:include <other>\n",
        "??=include <unsafe>\n",
        "\\\n#include \"unsafe\"\n",
        "_Pragma(\"x\")\n",
        "__has_include(\"a\")\n",
        "import \"sensitive.hpp\";\n",
        "asm(\"nop\");\n",
        "@import Something;",
        "module secret;",
        "\\u0023include \"other\"",
        "int x;\rint y;",
        "-----BEGIN PRIVATE KEY-----",
    ] {
        assert!(
            !accepted(SOURCE, "math.hpp", &[HEADER, extra.as_bytes()].concat()),
            "{extra}"
        );
        assert!(
            !accepted(&[SOURCE, extra.as_bytes()].concat(), "math.hpp", HEADER),
            "{extra}"
        );
    }
    for invalid in [
        vec![],
        vec![b'a'; 8193],
        vec![b'\n'; 8193],
        vec![b'a'; 128 * 1024 + 1],
        vec![0xff],
    ] {
        assert!(!accepted(SOURCE, "math.hpp", &invalid));
    }
    let mut first = query();
    first.identifier = "math".into();
    first.position = Position {
        line: 0,
        character: 10,
    };
    assert!(
        first
            .verify_pair(Recipe::CppDefinition, SOURCE, "math.hpp", HEADER)
            .is_err()
    );
}

#[test]
fn r776_header_locations_are_file_specific_exact_utf16_spans_and_require_real_header_resolution() {
    let def = point(REMOTE, 11);
    let result = json!([point(URI, 30), def, point(URI, 20)]);
    let answer = query()
        .parse_pair(
            Recipe::CppReferences,
            SOURCE,
            ("math.hpp", HEADER),
            &json!([def]),
            Some(&result),
            "bound".into(),
        )
        .unwrap();
    assert_eq!(answer.ranges.len(), 2);
    assert_eq!(answer.ranges[0].start.character, 20);
    let query = query();
    let pair = answer.paired.as_ref().unwrap();
    let view = pair.response(&answer, &query, "a", "owner").unwrap();
    assert_eq!(view["references"]["source"].as_array().unwrap().len(), 2);
    assert_eq!(view["references"]["header"], json!([def["range"]]));
    assert_eq!(view["headerDefinition"], def["range"]);
    assert_eq!(view["view"], "publicHeader");
    for secret in ["file:", "/review/", "math.hpp", "return", "main()", "bound"] {
        assert!(!view.to_string().contains(secret));
    }
    let only_source = json!([point(URI, 20)]);
    let answer = query
        .parse_pair(
            Recipe::CppReferences,
            SOURCE,
            ("math.hpp", HEADER),
            &def,
            Some(&only_source),
            "bound".into(),
        )
        .unwrap();
    assert!(answer.paired.as_ref().unwrap().references.is_empty());
    let text = "#pragma once\n/*🌱*/ int total() {return 7;}\n";
    // The leading comment takes six UTF-16 units, then five units for ' int '.
    assert!(
        query
            .parse_pair(
                Recipe::CppDefinition,
                SOURCE,
                ("math.hpp", text.as_bytes()),
                &def,
                None,
                "b".into()
            )
            .is_ok()
    );
    assert!(
        query
            .parse_pair(
                Recipe::CppDefinition,
                SOURCE,
                ("math.hpp", text.as_bytes()),
                &point(REMOTE, 10),
                None,
                "b".into()
            )
            .is_err()
    );
}

#[test]
fn r776_header_definition_and_reference_projections_never_ignore_disallowed_or_ambiguous_locations()
{
    let q = query();
    let good = point(REMOTE, 11);
    let cursor = point(URI, 20);
    let read = |def: &Value, refs: Option<&Value>| {
        q.parse_pair(
            Recipe::CppReferences,
            SOURCE,
            ("math.hpp", HEADER),
            def,
            refs,
            "binding".into(),
        )
    };
    let expected = json!([cursor]);
    for raw in [
        Value::Null,
        json!([]),
        cursor.clone(),
        json!([good, good]),
        point(REMOTE, 12),
        point("file:///review/other.h", 11),
        point("file:///review/%6dath.hpp", 11),
        point("file://localhost/review/math.hpp", 11),
        point("file:///review/../review/math.hpp", 11),
        json!({"uri":REMOTE,"range":good["range"],"command":"run"}),
        json!({"uri":REMOTE,"range":{"start":{"line":1,"character":11},"end":{"line":2,"character":16}}}),
    ] {
        assert!(read(&raw, Some(&expected)).is_err());
    }
    assert!(read(&good, None).is_err());
    for refs in [
        Value::Null,
        json!([]),
        json!([good]),
        json!([cursor, cursor]),
        json!([cursor, good, good]),
        json!([cursor, point(REMOTE, 20)]),
        json!([cursor, point("file:///outside.hpp", 11)]),
        json!([cursor,{"uri":REMOTE,"range":good["range"],"version":2}]),
        json!(vec![cursor.clone(); 129]),
    ] {
        assert!(read(&good, Some(&refs)).is_err());
    }
    assert!(
        q.parse_pair(
            Recipe::CppDefinition,
            SOURCE,
            ("math.hpp", HEADER),
            &good,
            Some(&expected),
            "other".into()
        )
        .is_err()
    );
    assert!(
        q.parse(
            Recipe::CppDefinition,
            std::str::from_utf8(SOURCE).unwrap(),
            &good,
            "single".into()
        )
        .is_err()
    );
}
