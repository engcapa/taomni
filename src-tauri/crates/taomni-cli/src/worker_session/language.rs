//! A language result carries checked token locations, never source text,
//! resource operations, server commands or filesystem paths.
use super::{operation, size};
use serde_json::Value;
#[path = "language_header.rs"]
mod header;
#[path = "language_headers.rs"]
mod headers;
#[path = "language_rename.rs"]
mod rename_preview;

pub(super) const DEFINITION: &str = "lsp.definition";
pub(super) const REFERENCES: &str = "lsp.references";
pub(super) const RENAME: &str = "lsp.rename";

fn token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn position(raw: &Value) -> Option<(u64, u64)> {
    let row = raw["line"].as_u64()?;
    let col = raw["character"].as_u64()?;
    (size(raw, 2) && row < 8192 && col <= 8192).then_some((row, col))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    if expected["view"] == "publicRename" {
        return rename_preview::valid(expected, body);
    }
    if expected["view"] == "publicHeaders" {
        return headers::valid(expected, body);
    }
    if expected.get("view").is_some() {
        return header::valid(expected, body);
    }
    let rename = expected["action"] == RENAME;
    let recipe = match expected["action"].as_str() {
        Some(DEFINITION) => "cpp-definition",
        Some(REFERENCES) => "cpp-references",
        Some(RENAME) => "cpp-rename-preview",
        _ => return false,
    };
    let query = &body["query"];
    let Some(word) = query["identifier"].as_str().filter(|s| token(s)) else {
        return false;
    };
    let Some(selected) = position(&query["position"]) else {
        return false;
    };
    let Some(ranges) = body["ranges"].as_array() else {
        return false;
    };
    if !size(body, 7)
        || body["action"] != expected["action"]
        || body["recipe"] != recipe
        || body["operationId"] != expected["operationId"]
        || !body["operationId"].as_str().is_some_and(operation)
        || body["exitCode"] != 0
        || !body["sha256"].as_str().is_some_and(|v| {
            v.len() == 64
                && v.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        || !size(query, if rename { 4 } else { 3 })
        || query["dryRun"] != rename
        || (rename
            && !query["replacement"]
                .as_str()
                .is_some_and(|s| token(s) && s != word))
        || ranges.len() > 128
        || selected.1 + word.len() as u64 > 8192
    {
        return false;
    }
    let mut previous = None;
    let mut found = false;
    for span in ranges {
        let Some(start) = position(&span["start"]) else {
            return false;
        };
        let Some(end) = position(&span["end"]) else {
            return false;
        };
        if !size(span, 2)
            || previous.is_some_and(|last| last > start)
            || start.0 != end.0
            || end.1 != start.1 + word.len() as u64
        {
            return false;
        }
        previous = Some(end);
        found |= start == selected;
    }
    !rename || found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID: &str = "cc865c45-8375-40fd-a880-aeee83dec179";

    #[test]
    fn r274_cli_binds_query_ranges_and_preview_without_server_edits_or_source() {
        let params = json!({"operationId":ID,"action":RENAME});
        let before = json!({"line":1,"character":6});
        let range = json!({"start":before,"end":{"line":1,"character":11}});
        let result = json!({"operationId":ID,"action":RENAME,"recipe":"cpp-rename-preview",
            "query":{"identifier":"total","replacement":"amount","position":before,"dryRun":true},
            "exitCode":0,"ranges":[range],"sha256":"c".repeat(64)});
        assert!(valid(&params, &result));
        assert!(!valid(
            &json!({"operationId":ID,"action":DEFINITION}),
            &result
        ));
        for (path, value) in [
            ("/query/identifier", json!("new name")),
            ("/query/replacement", json!("total")),
            ("/query/dryRun", json!(false)),
            ("/query/position/line", json!(2)),
            ("/recipe", json!("cpp-definition")),
            ("/exitCode", json!(1)),
            ("/ranges/0/end/line", json!(4)),
            ("/ranges/0/end/character", json!(12)),
            ("/sha256", json!("short")),
            ("/ranges", json!([])),
            ("/ranges", json!([range, range])),
        ] {
            let mut bad = result.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(!valid(&params, &bad), "{path}");
        }
        let mut bad = result.clone();
        bad["ranges"][0]["uri"] = json!("file:///outside");
        assert!(!valid(&params, &bad));
        for (action, recipe) in [
            (DEFINITION, "cpp-definition"),
            (REFERENCES, "cpp-references"),
        ] {
            let mut view = result.clone();
            view["action"] = json!(action);
            view["recipe"] = json!(recipe);
            view["query"] = json!({"identifier":"total","position":before,"dryRun":false});
            let params = json!({"operationId":ID,"action":action});
            assert!(valid(&params, &view));
            view["ranges"] = json!([]);
            assert!(valid(&params, &view));
            view["source"] = json!("private");
            assert!(!valid(&params, &view));
        }
    }
}
