use super::*;

const CODE: &str = "int sample = 0;\nint test(){ return sample; }\n";
const RENAME: Recipe = Recipe::CppRenamePreview;

fn pick(rename: bool) -> Query {
    Query {
        position: Position {
            line: 1,
            character: 19,
        },
        identifier: "sample".into(),
        replacement: rename.then(|| "total".into()),
        dry_run: rename,
    }
}

fn range(line: u32, start: u32) -> Value {
    json!({"start":{"line":line,"character":start},"end":{"line":line,"character":start+6}})
}

#[test]
fn r274_lsp_query_pins_standalone_ascii_tokens_at_utf16_boundaries() {
    let mut q = pick(false);
    assert!(q.verify(Recipe::CppDefinition, CODE).is_ok());
    assert!(q.verify(RENAME, CODE).is_err());
    assert!(q.verify(Recipe::CppObject, CODE).is_err());
    let src = "/*中🌿*/ int sample;";
    q.position = Position {
        line: 0,
        character: 12,
    };
    assert!(q.verify(Recipe::CppReferences, src).is_ok());
    for at in [0, 4, 11, 13, u32::MAX] {
        q.position.character = at;
        assert!(q.verify(Recipe::CppReferences, src).is_err());
    }
    q.position.character = 4;
    for bad in [
        "int sample_id;",
        "intsample;",
        "int sample2;",
        "int sample$;",
        "int sample文;",
        "int sample;\n// password=example",
        "int sample;\u{202e}",
    ] {
        assert!(q.verify(Recipe::CppDefinition, bad).is_err(), "{bad}");
    }
    for name in [
        "sample",
        "",
        "$next",
        "2bad",
        "source.cpp",
        "new\nname",
        "ghp_appendonly",
    ] {
        let mut edit = pick(true);
        edit.replacement = Some(name.into());
        assert!(edit.verify(RENAME, CODE).is_err());
    }
}

#[test]
fn r274_lsp_locations_are_exact_local_bounded_and_canonical() {
    let q = pick(false);
    let first = json!({"uri":URI,"range":range(0,4)});
    let second = json!({"uri":URI,"range":range(1,19)});
    let one = q
        .parse(Recipe::CppDefinition, CODE, &first, "one".into())
        .unwrap();
    assert_eq!(one.ranges.len(), 1);
    let many = q
        .parse(
            Recipe::CppReferences,
            CODE,
            &json!([second, first]),
            "many".into(),
        )
        .unwrap();
    assert_eq!(many.ranges.len(), 2);
    assert_eq!(many.ranges[0].start.line, 0);
    assert!(
        q.parse(Recipe::CppReferences, CODE, &Value::Null, String::new())
            .unwrap()
            .ranges
            .is_empty()
    );
    assert!(
        q.parse(Recipe::CppReferences, CODE, &first, String::new())
            .is_err()
    );
    for bad in [
        json!([first, first]),
        json!([{"uri":"file:///review/other.cpp","range":range(0,4)}]),
        json!([{"uri":URI,"range":range(0,3)}]),
        json!([{"uri":URI,"range":range(0,4),"text":"private"}]),
        json!([{"uri":URI,"range":range(2,4)}]),
        Value::Array(vec![first; 129]),
    ] {
        assert!(
            q.parse(Recipe::CppReferences, CODE, &bad, String::new())
                .is_err()
        );
    }
}

#[test]
fn r274_rename_accepts_only_the_reviewed_dry_run_and_never_resource_operations() {
    let q = pick(true);
    let edits =
        json!([{"range":range(0,4),"newText":"total"},{"range":range(1,19),"newText":"total"}]);
    let raw = json!({"changes":{(URI):edits}});
    let changes =
        json!({"documentChanges":[{"textDocument":{"uri":URI,"version":1},"edits":edits}]});
    for ok in [&raw, &changes] {
        let answer = q.parse(RENAME, CODE, ok, "identity".into()).unwrap();
        assert_eq!(answer.ranges.len(), 2);
        assert_eq!(answer.binding, "identity");
    }
    let mut foreign = raw.clone();
    foreign["changes"]["file:///outside.cpp"] = edits.clone();
    let mut changed = raw.clone();
    changed["changes"][URI][0]["newText"] = json!("unauthorized");
    let mut stale = changes.clone();
    stale["documentChanges"][0]["textDocument"]["version"] = json!(2);
    for bad in [
        foreign,
        changed,
        stale,
        Value::Null,
        json!({"changes":{(URI):[edits[0]]}}),
        json!({"changes":{(URI):[edits[1],edits[1]]}}),
        json!({"documentChanges":[{"kind":"create","uri":URI}]}),
        json!({"changes":{(URI):edits},"changeAnnotations":{}}),
    ] {
        assert!(q.parse(RENAME, CODE, &bad, "identity".into()).is_err());
    }
}
