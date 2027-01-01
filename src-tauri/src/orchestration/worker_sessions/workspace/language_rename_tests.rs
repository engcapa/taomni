use super::*;

const SOURCE: &str = "#include \"bridge.hpp\"\nint main() { return total() + total(); }\n";
const BRIDGE: &str =
    "#pragma once\n#include \"math.hpp\"\ninline int twice() { return total() * 2; }\n";
const MATH: &str = "#pragma once\ninline int total() { return 7; }\n";
const FIRST: &str = "file:///review/bridge.hpp";
const SECOND: &str = "file:///review/math.hpp";
const PREVIEW: Recipe = Recipe::CppRenamePreview;

fn files() -> Vec<(String, Zeroizing<Vec<u8>>)> {
    [("bridge.hpp", BRIDGE), ("math.hpp", MATH)]
        .into_iter()
        .map(|(name, body)| (name.to_string(), Zeroizing::new(body.as_bytes().to_vec())))
        .collect()
}

fn query() -> Query {
    serde_json::from_value(
        json!({"position":{"line":1,"character":20},"identifier":"total",
        "replacement":"amount","dryRun":true}),
    )
    .unwrap()
}
fn range(line: u32, column: u32) -> Value {
    json!({"start":{"line":line,"character":column},"end":{"line":line,"character":column+5}})
}
fn definition() -> Value {
    json!({"uri":SECOND,"range":range(1,11)})
}
fn references() -> Value {
    json!([{"uri":URI,"range":range(1,30)},{"uri":FIRST,"range":range(2,28)},{"uri":URI,"range":range(1,20)}])
}
fn edit(line: u32, column: u32) -> Value {
    json!({"range":range(line,column),"newText":"amount"})
}
fn changes() -> Value {
    json!({"changes":{(URI):[edit(1,30),edit(1,20)],(FIRST):[edit(2,28)],(SECOND):[edit(1,11)]}})
}

fn document_changes() -> Value {
    json!({"documentChanges":[
        {"textDocument":{"uri":SECOND,"version":null},"edits":[edit(1,11)]},
        {"textDocument":{"uri":URI,"version":1},"edits":[edit(1,20),edit(1,30)]},
        {"textDocument":{"uri":FIRST,"version":null},"edits":[edit(2,28)]}
    ]})
}

fn complete(source: &str, files: &Files, refs: &Value, edits: &Value) -> Result<Answer> {
    let q = query();
    let evidence = q.rename_evidence(
        PREVIEW,
        source.as_bytes(),
        files,
        &definition(),
        refs,
        "bound".into(),
    )?;
    q.confirm_rename(evidence, source.as_bytes(), files, edits)
}

#[test]
fn r1026_group_rename_checks_the_same_semantics_in_both_workspace_edit_encodings() {
    for include_definition in [false, true] {
        for data in [changes(), document_changes()] {
            let mut refs = references();
            if include_definition {
                refs.as_array_mut().unwrap().push(definition());
            }
            let answer = complete(SOURCE, &files(), &refs, &data).unwrap();
            let set = answer.headers.as_ref().unwrap();
            let hashes = set.hashes.iter().map(String::as_str).collect::<Vec<_>>();
            let result = set
                .response(&answer, &query(), "source", &hashes, "operation")
                .unwrap();
            assert_eq!(result["view"], "publicRename");
            assert_eq!(
                result["changes"]["source"],
                json!([range(1, 20), range(1, 30)])
            );
            assert_eq!(
                result["changes"]["headers"],
                json!([[range(2, 28)], [range(1, 11)]])
            );
            assert!(result.get("references").is_none());
            for (index, content) in [SOURCE, BRIDGE, MATH].iter().enumerate() {
                let expected = content.replace("total", "amount");
                assert_eq!(
                    result["candidateDigests"][index],
                    hex::encode(Sha256::digest(expected.as_bytes()))
                );
            }
            for hidden in [
                "bridge.hpp",
                "math.hpp",
                "/review/",
                "return",
                "newText",
                "applyEdit",
                "uri",
                "documentChanges",
                "inline int",
            ] {
                assert!(!result.to_string().contains(hidden));
            }
        }
    }
}

#[test]
fn r1026_rename_cannot_publish_only_references_or_manufacture_a_definition_edit() {
    let files = files();
    let q = query();
    let positions = q
        .rename_evidence(
            PREVIEW,
            SOURCE.as_bytes(),
            &files,
            &definition(),
            &references(),
            "bound".into(),
        )
        .unwrap();
    let set = positions.answer.headers.as_ref().unwrap();
    let hashes = set.hashes.iter().map(String::as_str).collect::<Vec<_>>();
    assert!(
        set.response(&positions.answer, &q, "source", &hashes, "op")
            .is_err()
    );
    for omitted in [URI, FIRST, SECOND] {
        let mut partial = changes();
        partial["changes"].as_object_mut().unwrap().remove(omitted);
        assert!(
            complete(SOURCE, &files, &references(), &partial).is_err(),
            "{omitted}"
        );
    }
    let mut refs = references();
    refs.as_array_mut().unwrap().remove(1);
    assert!(complete(SOURCE, &files, &refs, &changes()).is_err());
    let mut edits = changes();
    edits["changes"].as_object_mut().unwrap().remove(FIRST);
    assert!(complete(SOURCE, &files, &refs, &edits).is_err());
}

#[test]
fn r1026_rename_rejects_resource_edits_aliases_unknown_fields_repeated_files_and_stale_versions() {
    for invalid in 0..17 {
        let mut data = document_changes();
        match invalid {
            0 => data["documentChanges"][0]["kind"] = json!("rename"),
            1 => {
                data["documentChanges"][1]["textDocument"]["uri"] =
                    json!("file:///review/%73ource.cpp")
            }
            2 => {
                data["documentChanges"][2]["textDocument"]["uri"] = json!("file:///review/MATH.hpp")
            }
            3 => data["documentChanges"][1]["textDocument"]["version"] = json!(2),
            4 => data["documentChanges"][2]["textDocument"]["version"] = json!(1),
            5 => data["documentChanges"][0]["edits"][0]["annotationId"] = json!("unseen"),
            6 => data["documentChanges"][1]["edits"][0]["newText"] = json!("amount();"),
            7 => data["documentChanges"][1]["edits"][1] = edit(1, 20),
            8 => data["documentChanges"][1]["edits"][1]["range"]["start"]["character"] = json!(31),
            9 => data["documentChanges"][2]["edits"] = json!([]),
            10 => data["changes"] = changes()["changes"].clone(),
            11 => data["documentChanges"]
                .as_array_mut()
                .unwrap()
                .push(document_changes()["documentChanges"][0].clone()),
            12 => data["documentChanges"]
                .as_array_mut()
                .unwrap()
                .push(json!({"kind":"create","uri":"file:///other"})),
            13 => data["documentChanges"][0]["edits"] = json!(vec![edit(1, 11); 129]),
            14 => {
                data["documentChanges"][0]["textDocument"]["uri"] =
                    json!("file:///review/../math.hpp")
            }
            15 => data["documentChanges"][0]["edits"][0]["range"]["end"]["line"] = json!(2),
            _ => {
                data["documentChanges"][2]["textDocument"]["uri"] = json!("https://invalid.invalid")
            }
        }
        assert!(
            complete(SOURCE, &files(), &references(), &data).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn r1026_rename_rejects_reserved_sensitive_collision_and_ambiguous_symbols() {
    let originals = files();
    for word in [
        "main",
        "total",
        "amount()",
        "int",
        "this",
        "and",
        "import",
        "__func__",
        "id__new",
        "apiKey",
        "TOKEN",
        "ghp_abcdefghijkl",
        "password",
        "a123456789000123456789000",
    ] {
        let mut q = query();
        q.replacement = Some(word.into());
        assert!(
            q.verify_group(PREVIEW, SOURCE.as_bytes(), &originals)
                .is_err(),
            "{word}"
        );
    }
    for word in ["amount", "total"] {
        let conflict = format!("{SOURCE}int demo() {{ int {word} = 1; return {word}; }}\n");
        assert!(complete(&conflict, &originals, &references(), &changes()).is_err());
        let mut other = files();
        other[0]
            .1
            .extend_from_slice(format!("inline int {word} = 2;\n").as_bytes());
        assert!(complete(SOURCE, &other, &references(), &changes()).is_err());
    }
    let q = query();
    assert!(
        q.verify_headers(PREVIEW, SOURCE.as_bytes(), &originals)
            .is_err()
    );
    // A dry-run rename may propose direct dependencies for separate review.
    // It cannot use ordinary lookup, skip a header, or accept a name collision.
    assert_eq!(
        q.dependency_names(PREVIEW, SOURCE.as_bytes(), false)
            .unwrap(),
        ["bridge.hpp"]
    );
    assert_eq!(
        q.dependency_names(PREVIEW, BRIDGE.as_bytes(), true)
            .unwrap(),
        ["math.hpp"]
    );
    assert!(
        q.dependency_names(Recipe::CppReferences, SOURCE.as_bytes(), false)
            .is_err()
    );
    let collision = format!("{SOURCE}int amount = 0;\n");
    assert!(
        q.dependency_names(PREVIEW, collision.as_bytes(), false)
            .is_err()
    );
    assert!(
        q.verify_group(Recipe::CppReferences, SOURCE.as_bytes(), &originals)
            .is_err()
    );
    assert!(q.verify_group(PREVIEW, SOURCE.as_bytes(), &[]).is_err());
    let mut not_dry = query();
    not_dry.dry_run = false;
    assert!(
        not_dry
            .dependency_names(PREVIEW, SOURCE.as_bytes(), false)
            .is_err()
    );
    assert!(
        not_dry
            .verify_group(PREVIEW, SOURCE.as_bytes(), &originals)
            .is_err()
    );
}

#[test]
fn r1026_single_header_rename_keeps_crlf_utf16_coordinates_and_unchanged_bytes() {
    let source = "#include \"math.hpp\"\r\n/*😀*/ int main() { return total(); }\r\n";
    let offset = source
        .lines()
        .nth(1)
        .unwrap()
        .split_once("total")
        .unwrap()
        .0
        .encode_utf16()
        .count() as u32;
    assert_eq!(offset, 27);
    let files = files();
    let selected = &files[1..];
    let mut q = query();
    q.position.character = offset;
    let refs = json!([{"uri":URI,"range":range(1,offset)}]);
    let evidence = q
        .rename_evidence(
            PREVIEW,
            source.as_bytes(),
            selected,
            &definition(),
            &refs,
            "bind".into(),
        )
        .unwrap();
    let changes = json!({"changes":{(URI):[edit(1,offset)],(SECOND):[edit(1,11)]}});
    let answer = q
        .confirm_rename(evidence, source.as_bytes(), selected, &changes)
        .unwrap();
    let after = answer.headers.unwrap().after.unwrap();
    assert_eq!(after.len(), 2);
    assert_eq!(
        after[0],
        hex::encode(Sha256::digest(source.replace("total", "amount").as_bytes()))
    );
    assert_eq!(&selected[0].1[..], MATH.as_bytes());
    q.position.character = offset + 1;
    assert!(
        q.verify_group(PREVIEW, source.as_bytes(), selected)
            .is_err()
    );
}

#[test]
fn r1026_rename_prohibits_hidden_text_and_bounds_the_projected_content_too() {
    let mut too_long = SOURCE.trim_end().to_string();
    too_long.push_str(&" ".repeat(8191 - SOURCE.lines().nth(1).unwrap().len()));
    assert!(
        query()
            .verify_group(PREVIEW, too_long.as_bytes(), &files())
            .is_ok()
    );
    assert!(complete(&too_long, &files(), &references(), &changes()).is_err());
    let hidden = SOURCE.replace("main", "ma\u{202E}in");
    assert!(
        query()
            .verify_group(PREVIEW, hidden.as_bytes(), &files())
            .is_err()
    );
    let files = files();
    let q = query();
    let proof = q
        .rename_evidence(
            PREVIEW,
            SOURCE.as_bytes(),
            &files,
            &definition(),
            &references(),
            "bound".into(),
        )
        .unwrap();
    let mut changed = self::files();
    changed[1].1.extend_from_slice(b"\n");
    assert!(
        q.confirm_rename(proof, SOURCE.as_bytes(), &changed, &changes())
            .is_err()
    );
}

#[test]
fn r1026_rename_evidence_cannot_be_rebound_to_a_different_source_or_replacement() {
    let files = files();
    let q = query();
    let prepared = || {
        q.rename_evidence(
            PREVIEW,
            SOURCE.as_bytes(),
            &files,
            &definition(),
            &references(),
            "bound".into(),
        )
        .unwrap()
    };
    let source = format!("{SOURCE}// note\n");
    assert!(
        q.confirm_rename(prepared(), source.as_bytes(), &files, &changes())
            .is_err()
    );
    let mut other = query();
    other.replacement = Some("fresh".into());
    let changed =
        serde_json::from_str::<Value>(&changes().to_string().replace("amount", "fresh")).unwrap();
    assert!(
        other
            .confirm_rename(prepared(), SOURCE.as_bytes(), &files, &changed)
            .is_err()
    );
}
