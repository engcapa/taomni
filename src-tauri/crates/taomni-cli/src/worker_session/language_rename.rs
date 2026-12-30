//! Only the selected names, verified symbol ranges and content digests.
//! Never accept an executable edit, additional text, filename or URI.
use super::{
    header::{check_rows, hash, span},
    *,
};
use std::collections::BTreeSet;

const RESERVED: &str = "alignas alignof and and_eq asm auto bitand bitor bool break case catch char char8_t \
char16_t char32_t class compl concept const consteval constexpr constinit const_cast continue co_await co_return \
co_yield decltype default delete do double dynamic_cast else enum explicit export extern false final float for \
friend goto if import inline int long main module mutable namespace new noexcept not not_eq nullptr operator \
or or_eq override private protected public register reinterpret_cast requires return short signed sizeof \
static static_assert static_cast struct switch template this thread_local throw true try typedef typeid \
typename union unsigned using virtual void volatile wchar_t while xor xor_eq";

fn name(value: &Value) -> Option<&str> {
    let word = value.as_str().filter(|v| token(v) && !v.contains("__"))?;
    if RESERVED.split_ascii_whitespace().any(|v| v == word) {
        return None;
    }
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
    .any(|p| lower.starts_with(*p))
        || [
            "password",
            "passwd",
            "secret",
            "token",
            "credential",
            "privatekey",
            "private_key",
            "api_key",
            "apikey",
            "cookie",
            "authorization",
            "bearer",
        ]
        .iter()
        .any(|p| lower.contains(*p))
        || lower
            .split(|ch: char| !ch.is_ascii_hexdigit())
            .any(|v| v.len() >= 24)
    {
        None
    } else {
        Some(word)
    }
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let q = &body["query"];
    let changes = &body["changes"];
    let definition = &body["headerDefinition"];
    let (Some(word), Some(replacement), Some(cursor)) = (
        name(&q["identifier"]),
        name(&q["replacement"]),
        position(&q["position"]),
    ) else {
        return false;
    };
    let (Some(source), Some(groups), Some(headers), Some(candidate)) = (
        changes["source"].as_array(),
        changes["headers"].as_array(),
        body["headerDigests"].as_array(),
        body["candidateDigests"].as_array(),
    ) else {
        return false;
    };
    let Some(ordinal) = definition["ordinal"].as_u64() else {
        return false;
    };
    if !size(expected, 3)
        || expected["view"] != "publicRename"
        || expected["action"] != RENAME
        || !size(body, 11)
        || body["action"] != RENAME
        || body["view"] != "publicRename"
        || body["exitCode"] != 0
        || body["operationId"] != expected["operationId"]
        || !body["operationId"]
            .as_str()
            .is_some_and(super::super::debug::id)
        || body["recipe"] != "cpp-rename-preview"
        || !size(q, 4)
        || q["dryRun"] != true
        || word == replacement
        || cursor.0 == 0
        || !size(definition, 2)
        || span(&definition["range"], word).is_none()
        || !size(changes, 2)
        || !(1..=8).contains(&headers.len())
        || !(1..=headers.len() as u64).contains(&ordinal)
        || groups.len() != headers.len()
        || candidate.len() != headers.len() + 1
        || !(1..128).contains(&source.len())
        || !check_rows(source, word, Some(cursor))
        || !hash(&body["sha256"])
        || !hash(&candidate[0])
        || candidate[0] == body["sha256"]
    {
        return false;
    }
    let mut seen = BTreeSet::from([body["sha256"].as_str()]);
    let mut remaining = 128 - source.len();
    for (i, group) in groups.iter().enumerate() {
        let Some(rows) = group.as_array() else {
            return false;
        };
        if rows.len() > remaining
            || !check_rows(rows, word, None)
            || !hash(&headers[i])
            || !seen.insert(headers[i].as_str())
            || !hash(&candidate[i + 1])
            || (rows.is_empty() != (headers[i] == candidate[i + 1]))
            || (i + 1 == ordinal as usize && !rows.contains(&definition["range"]))
        {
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
    const CMD: &str = "rename-with-headers-preview";
    fn parse(name: &str, flags: &str) -> Option<Value> {
        let args = format!("orchestration {name} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (op, data) = crate::parse_subcommand(name, &args).ok()?;
        assert_eq!(op, "domain.execute");
        Some(data)
    }
    fn frame() -> (Value, Value) {
        let range = |offset: u64| json!({"start":{"line":1,"character":offset},"end":{"line":1,"character":offset+5}});
        let request = json!({"action":RENAME,"operationId":ID,"view":"publicRename"});
        let response = json!({"ok":true,"seq":"4","requestId":"preview","result":{
            "view":"publicRename","action":RENAME,"recipe":"cpp-rename-preview","operationId":ID,"exitCode":0,
            "query":{"identifier":"total","replacement":"amount","dryRun":true,"position":{"line":1,"character":20}},
            "sha256":"a".repeat(64),"headerDigests":["b".repeat(64),"c".repeat(64)],
            "headerDefinition":{"ordinal":2,"range":range(11)},
            "changes":{"source":[range(20),range(30)],"headers":[[],[range(11)]]},
            "candidateDigests":["d".repeat(64),"b".repeat(64),"e".repeat(64)]}});
        (request, response)
    }

    #[test]
    fn r1026_rename_group_cli_requires_a_single_explicit_nonretrying_claim() {
        let (req, reply) = frame();
        let flags = format!("--operation-id {ID} --json --lease-stdin");
        assert!(supports(CMD));
        assert_eq!(parse(CMD, &flags), Some(req.clone()));
        assert_eq!(expected(&req), Some(req.clone()));
        assert!(checked(&req, &reply, "preview"));
        for flag in [
            "--retry-request old",
            "--view publicRename",
            "--path a.hpp",
            "--replacement amount",
            "--apply",
            "--json",
            "--headers 1",
        ] {
            assert!(parse(CMD, &format!("{flags} {flag}")).is_none());
        }
        for broken in [
            flags.replace("--json", ""),
            flags.replace("--lease-stdin", ""),
            flags.replace("4d3d", "1d3d"),
            flags.replace("9f51", "1f51"),
            flags.replace(ID, &ID.to_uppercase()),
        ] {
            assert!(parse(CMD, &broken).is_none());
        }
        for legacy in [
            "rename-preview",
            "definition-with-header-result",
            "references-with-headers-result",
        ] {
            assert!(!checked(&parse(legacy, &flags).unwrap(), &reply, "preview"));
        }
    }

    #[test]
    fn r1026_rename_group_cli_rejects_ambiguous_coordinates_unapproved_material_and_inconsistent_hashes()
     {
        let (request, good) = frame();
        let result = &good["result"];
        for (pointer, value) in [
            ("/query/dryRun", json!(false)),
            ("/query/identifier", json!("secret")),
            ("/query/replacement", json!("total")),
            ("/query/replacement", json!("amount();")),
            ("/query/replacement", json!("class")),
            ("/query/replacement", json!("tokenValue")),
            ("/view", json!("publicHeaders")),
            ("/headerDefinition/ordinal", json!(1)),
            ("/headerDigests/0", result["sha256"].clone()),
            ("/candidateDigests/0", result["sha256"].clone()),
            ("/candidateDigests/1", json!("9".repeat(64))),
            ("/candidateDigests/2", result["headerDigests"][1].clone()),
            ("/candidateDigests/2", json!("0".repeat(64))),
            ("/changes/headers/1", json!([])),
            ("/changes/source/1", result["changes"]["source"][0].clone()),
            ("/changes/source/0/start/character", json!(21)),
            ("/query/position/character", json!(19)),
            (
                "/changes/source",
                json!(vec![result["changes"]["source"][0].clone(); 128]),
            ),
        ] {
            let mut reply = good.clone();
            *reply["result"].pointer_mut(pointer).unwrap() = value;
            assert!(!checked(&request, &reply, "preview"), "{pointer}");
        }
        for key in [
            "path",
            "code",
            "uri",
            "edits",
            "documentChanges",
            "args",
            "applied",
            "workspace",
        ] {
            let mut reply = good.clone();
            reply["result"][key] = json!("blocked");
            assert!(!checked(&request, &reply, "preview"));
        }
    }

    #[test]
    fn r1026_rename_group_status_and_single_header_are_strictly_separate_from_the_old_dry_run() {
        let (req, mut reply) = frame();
        let body = &mut reply["result"];
        body["headerDigests"] = json!(["c".repeat(64)]);
        body["changes"]["headers"] = json!([[body["headerDefinition"]["range"]]]);
        body["candidateDigests"] = json!(["d".repeat(64), "e".repeat(64)]);
        body["headerDefinition"]["ordinal"] = json!(1);
        assert!(checked(&req, &reply, "preview"));
        let status_req = json!({"action":"session.get","operationId":ID});
        reply["result"] = json!({"operationId":ID,"view":"publicRename","action":RENAME,"state":"ready","expiresAtMs":450});
        assert!(checked(&status_req, &reply, "preview"));
        assert!(!checked(&req, &reply, "preview"));
        reply["result"]["action"] = json!(DEFINITION);
        assert!(!checked(&status_req, &reply, "preview"));
    }
}
