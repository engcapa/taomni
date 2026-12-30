//! A separate scoped projection for 2–8 reviewed sibling headers.
//! No name, path, text, URI or extra role is ever accepted.
use super::{
    header::{check_rows, hash, span},
    *,
};
use std::collections::BTreeSet;

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let refs = match expected["action"].as_str() {
        Some(DEFINITION) if body["recipe"] == "cpp-definition" => false,
        Some(REFERENCES) if body["recipe"] == "cpp-references" => true,
        _ => return false,
    };
    let q = &body["query"];
    let Some(word) = q["identifier"].as_str().filter(|s| token(s)) else {
        return false;
    };
    let Some(selected) = position(&q["position"]) else {
        return false;
    };
    let Some(headers) = body["headerDigests"]
        .as_array()
        .filter(|a| (2..=8).contains(&a.len()))
    else {
        return false;
    };
    let lower = word.to_ascii_lowercase();
    let definition = &body["headerDefinition"];
    if !size(expected, 3)
        || expected["view"] != "publicHeaders"
        || !size(body, if refs { 10 } else { 9 })
        || body["view"] != expected["view"]
        || body["action"] != expected["action"]
        || body["operationId"] != expected["operationId"]
        || !body["operationId"].as_str().is_some_and(|s| {
            operation(s)
                && uuid::Uuid::parse_str(s)
                    .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == s)
        })
        || body["exitCode"] != 0
        || !size(q, 3)
        || q["dryRun"] != false
        || selected.0 == 0
        || selected.1 + word.len() as u64 > 8192
        || [
            "ghp_",
            "github_pat_",
            "ghs_",
            "gho_",
            "ghu_",
            "ghr_",
            "akia",
            "asia",
        ]
        .iter()
        .any(|prefix| lower.starts_with(*prefix))
        || !size(definition, 2)
        || !definition["ordinal"]
            .as_u64()
            .is_some_and(|n| (1..=headers.len() as u64).contains(&n))
        || span(&definition["range"], word).is_none()
    {
        return false;
    }
    let mut seen = BTreeSet::new();
    for value in std::iter::once(&body["sha256"]).chain(headers) {
        if !hash(value) || !seen.insert(value.as_str()) {
            return false;
        }
    }
    if !refs {
        return true;
    }
    let data = &body["references"];
    let (Some(source), Some(groups)) = (data["source"].as_array(), data["headers"].as_array())
    else {
        return false;
    };
    if !size(data, 2)
        || source.len() > 128
        || groups.len() != headers.len()
        || !check_rows(source, word, Some(selected))
    {
        return false;
    }
    let mut remaining = 128 - source.len();
    for group in groups {
        let Some(rows) = group.as_array() else {
            return false;
        };
        if rows.len() > remaining || !check_rows(rows, word, None) {
            return false;
        }
        remaining -= rows.len();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as checked};
    use serde_json::json;
    const ID: &str = "182d2d4f-8668-4d3d-9f51-0ab650123557";
    fn parse(name: &str, flags: &str) -> Option<Value> {
        let args: Vec<_> = format!("orchestration {name} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let (cmd, data) = crate::parse_subcommand(name, &args).ok()?;
        assert_eq!(cmd, "domain.execute");
        Some(data)
    }
    fn point(row: u64, col: u64) -> Value {
        json!({"start":{"line":row,"character":col},"end":{"line":row,"character":col+5}})
    }
    fn example(references: bool) -> (Value, Value) {
        let mut body = json!({"view":"publicHeaders","operationId":ID,"exitCode":0,
            "action":DEFINITION,"recipe":"cpp-definition","sha256":"a".repeat(64),
            "headerDigests":["b".repeat(64),"c".repeat(64),"d".repeat(64)],
            "query":{"position":{"line":1,"character":20},"identifier":"total","dryRun":false},
            "headerDefinition":{"ordinal":2,"range":point(1,11)}});
        if references {
            body["action"] = json!(REFERENCES);
            body["recipe"] = json!("cpp-references");
            body["references"] = json!({"source":[point(1,20),point(1,30)],"headers":[[point(2,21)],[],[point(1,19)]]});
        }
        (
            json!({"action":body["action"],"operationId":ID,"view":"publicHeaders"}),
            json!({"ok":true,"requestId":"tree","seq":"8","result":body}),
        )
    }

    #[test]
    fn r856_header_tree_cli_uses_a_separate_non_retrying_command_and_excludes_all_selectors() {
        for (cmd, refs) in [
            ("definition-with-headers-result", false),
            ("references-with-headers-result", true),
        ] {
            let (request, response) = example(refs);
            assert!(supports(cmd));
            let flags = format!("--operation-id {ID} --json --lease-stdin");
            assert_eq!(parse(cmd, &flags), Some(request.clone()));
            assert_eq!(expected(&request), Some(request.clone()));
            assert!(checked(&request, &response, "tree"));
            assert!(!checked(&request, &response, "other"));
            for opt in [
                "--retry-request any",
                "--path file",
                "--header a.h",
                "--headers a.h,b.h",
                "--role 1",
                "--position 1",
                "--json",
                "--lease-stdin",
            ] {
                assert!(parse(cmd, &format!("{flags} {opt}")).is_none());
            }
            for required in ["--lease-stdin", "--json"] {
                assert!(parse(cmd, &flags.replace(required, "")).is_none());
            }
            assert!(parse(cmd, &flags.replace(ID, &ID.to_ascii_uppercase())).is_none());
        }
    }

    #[test]
    fn r856_header_tree_cli_rejects_old_views_names_bad_ordinals_digests_or_untrusted_actions() {
        for refs in [false, true] {
            let (request, answer) = example(refs);
            let mut old = request.clone();
            old["view"] = json!("publicHeader");
            assert!(!checked(&old, &answer, "tree"));
            old.as_object_mut().unwrap().remove("view");
            assert!(!checked(&old, &answer, "tree"));
            for issue in 0..14 {
                let mut v = answer.clone();
                let body = &mut v["result"];
                match issue {
                    0 => body["view"] = json!("publicHeader"),
                    1 => body["headerDefinition"]["ordinal"] = json!(0),
                    2 => body["headerDefinition"]["ordinal"] = json!(4),
                    3 => body["headerDefinition"]["range"]["uri"] = json!("file:///other"),
                    4 => body["headerDigests"][0] = json!("a".repeat(64)),
                    5 => body["headerDigests"][1] = json!("b".repeat(64)),
                    6 => body["headerDigests"][1] = json!("C".repeat(64)),
                    7 => body["headerDigests"] = json!(["b".repeat(64)]),
                    8 => body["headerDefinition"]["range"] = point(1, 8190),
                    9 => body["query"]["position"]["line"] = json!(0),
                    10 => body["query"]["identifier"] = json!("ghp_x"),
                    11 => body["action"] = json!(RENAME),
                    12 => body["file"] = json!("helper.h"),
                    _ => body["headerDefinition"]["range"]["end"]["character"] = json!(12),
                }
                assert!(!checked(&request, &v, "tree"), "{issue}");
            }
        }
    }

    #[test]
    fn r856_header_tree_cli_checks_all_empty_roles_and_the_combined_reference_budget() {
        let (request, answer) = example(true);
        for issue in 0..7 {
            let mut v = answer.clone();
            let data = &mut v["result"]["references"];
            match issue {
                0 => data["headers"].as_array_mut().unwrap().truncate(2),
                1 => data["headers"][1] = json!([point(3, 7), point(3, 6)]),
                2 => data["headers"][1] = json!([point(3, 6), point(3, 7)]),
                3 => data["source"] = json!([point(1, 30)]),
                4 => data["source"] = json!([]),
                5 => data["headers"][0][0]["file"] = json!("arbitrary"),
                _ => data["headers"][0] = json!(false),
            }
            assert!(!checked(&request, &v, "tree"), "{issue}");
        }
        let mut full = answer;
        full["result"]["references"]["headers"][1] =
            json!((0..124).map(|n| point(n, 1)).collect::<Vec<_>>());
        assert!(checked(&request, &full, "tree"));
        full["result"]["references"]["headers"][1]
            .as_array_mut()
            .unwrap()
            .push(point(125, 1));
        assert!(!checked(&request, &full, "tree"));
        let mut state = json!({"ok":true,"requestId":"tree","seq":"9","result":{
            "operationId":ID,"view":"publicHeaders","action":REFERENCES,"state":"ready","expiresAtMs":1234}});
        let get = json!({"action":"session.get","operationId":ID});
        assert!(checked(&get, &state, "tree"));
        state["result"]["action"] = json!(RENAME);
        assert!(!checked(&get, &state, "tree"));
    }
}
