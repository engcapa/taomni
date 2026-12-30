//! The two-file view has its own closed response. A protocol location
//! can only use the fixed source or header role. No URI is accepted.
use super::*;

pub(super) type Point = (u64, u64);
pub(super) fn span(v: &Value, word: &str) -> Option<(Point, Point)> {
    let start = position(&v["start"])?;
    let end = position(&v["end"])?;
    if !size(v, 2) || start.0 != end.0 || start.1 + word.len() as u64 != end.1 {
        return None;
    }
    Some((start, end))
}

pub(super) fn hash(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 64
            && text.bytes().any(|b| b != b'0')
            && text
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

pub(super) fn check_rows(values: &[Value], word: &str, selection: Option<Point>) -> bool {
    let mut found = selection.is_none();
    let mut previous = None;
    for row in values {
        let Some((start, end)) = span(row, word) else {
            return false;
        };
        if previous.is_some_and(|last| last > start) || (selection.is_some() && start.0 == 0) {
            return false;
        }
        found |= selection == Some(start);
        previous = Some(end);
    }
    found
}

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
    let lower = word.to_ascii_lowercase();
    if [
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
    .any(|v| lower.starts_with(*v))
        || !size(expected, 3)
        || expected["view"] != "publicHeader"
        || !size(body, if refs { 10 } else { 9 })
        || body["view"] != "publicHeader"
        || body["action"] != expected["action"]
        || body["operationId"] != expected["operationId"]
        || !body["operationId"].as_str().is_some_and(|s| {
            operation(s) && uuid::Uuid::parse_str(s).is_ok_and(|id| id.get_version_num() == 4)
        })
        || body["exitCode"] != 0
        || !hash(&body["sha256"])
        || !hash(&body["headerSha256"])
        || body["sha256"] == body["headerSha256"]
        || !size(q, 3)
        || q["dryRun"] != false
        || selected.0 == 0
        || selected.1 + word.len() as u64 > 8192
        || span(&body["headerDefinition"], word).is_none()
    {
        return false;
    }
    if !refs {
        return true;
    }
    let result = &body["references"];
    let (Some(source), Some(header)) = (result["source"].as_array(), result["header"].as_array())
    else {
        return false;
    };
    size(result, 2)
        && source.len() + header.len() <= 128
        && check_rows(source, word, Some(selected))
        && check_rows(header, word, None)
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
    fn location(line: u64, col: u64) -> Value {
        json!({"start":{"line":line,"character":col},"end":{"line":line,"character":col+5}})
    }
    fn response(references: bool) -> Value {
        let mut body = json!({"view":"publicHeader","operationId":ID,"exitCode":0,
            "action":DEFINITION,"recipe":"cpp-definition","sha256":"a".repeat(64),"headerSha256":"b".repeat(64),
            "query":{"position":{"line":1,"character":20},"identifier":"total","dryRun":false},
            "headerDefinition":location(1,11)});
        if references {
            body["action"] = json!(REFERENCES);
            body["recipe"] = json!("cpp-references");
            body["references"] =
                json!({"source":[location(1,20),location(1,30)],"header":[location(1,11)]});
        }
        json!({"ok":true,"requestId":"paired","seq":"8","result":body})
    }
    #[test]
    fn r776_header_cli_uses_separate_commands_and_does_not_retry_or_accept_paths() {
        for (name, action) in [
            ("definition-with-header-result", DEFINITION),
            ("references-with-header-result", REFERENCES),
        ] {
            assert!(supports(name));
            let flags = format!("--operation-id {ID} --json --lease-stdin");
            let request = parse(name, &flags).unwrap();
            assert_eq!(
                request,
                json!({"action":action,"operationId":ID,"view":"publicHeader"})
            );
            assert_eq!(expected(&request), Some(request.clone()));
            for extra in [
                "--retry-request blind",
                "--header a.hpp",
                "--path name",
                "--position 1",
                "--args unsafe",
                "--project-files src",
                "--query x",
                "--lease-stdin",
                "--json",
                "--view other",
            ] {
                assert!(parse(name, &format!("{flags} {extra}")).is_none());
            }
            assert!(parse(name, &flags.replace("--json", "")).is_none());
            assert!(parse(name, &flags.replace("--lease-stdin", "")).is_none());
            let reply = response(action == REFERENCES);
            assert!(checked(&request, &reply, "paired"));
            assert!(!checked(&request, &reply, "another"));
            assert!(!checked(
                &json!({"action":action,"operationId":ID}),
                &reply,
                "paired"
            ));
        }
        assert!(!supports("rename-with-header-result"));
    }

    #[test]
    fn r776_header_cli_requires_exact_roles_symbol_lengths_and_nonoverlapping_ordered_positions() {
        let request = json!({"action":REFERENCES,"operationId":ID,"view":"publicHeader"});
        let answer = response(true);
        for point in 0..20 {
            let mut envelope = answer.clone();
            let r = &mut envelope["result"];
            match point {
                0 => r["headerSha256"] = r["sha256"].clone(),
                1 => r["headerSha256"] = json!("B".repeat(64)),
                2 => r["query"]["dryRun"] = json!(true),
                3 => r["query"]["position"]["line"] = json!(0),
                4 => r["references"]["source"] = json!([]),
                5 => r["references"]["header"] = json!([location(1, 11), location(1, 11)]),
                6 => r["references"]["source"] = json!([location(1, 30), location(1, 20)]),
                7 => r["references"]["source"] = json!([location(1, 20), location(1, 22)]),
                8 => r["references"]["source"] = json!([location(1, 22)]),
                9 => r["references"]["other"] = json!([]),
                10 => r["headerDefinition"]["uri"] = json!("file:///other"),
                11 => r["headerDefinition"]["end"]["character"] = json!(15),
                12 => r["headerDefinition"]["start"]["line"] = json!(8192),
                13 => r["query"]["identifier"] = json!("alias/other"),
                14 => r["query"]["replacement"] = json!("other"),
                15 => r["view"] = json!("else"),
                16 => r["operationId"] = json!("wrong"),
                17 => r["exitCode"] = json!(1),
                18 => r["recipe"] = json!("cpp-rename-preview"),
                _ => {
                    r["references"]["header"] =
                        json!((0..127).map(|n| location(n, 0)).collect::<Vec<_>>())
                }
            }
            assert!(!checked(&request, &envelope, "paired"), "{point}");
        }
        let mut status = response(true);
        status["result"] = json!({"operationId":ID,"action":REFERENCES,"state":"ready","expiresAtMs":3,"view":"publicHeader"});
        assert!(checked(
            &json!({"action":"session.get","operationId":ID}),
            &status,
            "paired"
        ));
        status["result"]["action"] = json!(RENAME);
        assert!(!checked(
            &json!({"action":"session.get","operationId":ID}),
            &status,
            "paired"
        ));
    }
}
