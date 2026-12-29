//! The desktop alone selects a public note or title query. An operation
//! receipt can yield exactly the approved plain-text projection once.
use super::{Value, operation, size};

pub(super) const NOTE_READ: &str = "notes.read";
pub(super) const NOTE_SEARCH: &str = "notes.search";

fn plain(text: &str) -> bool {
    !text.contains("://")
        && !text.chars().any(|c| (c.is_control() && !matches!(c, '\n'|'\t'))
            || matches!(c,'<'|'>'|'\u{200b}'..='\u{200d}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}'))
}

fn title(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        (1..=256).contains(&s.len())
            && s.trim() == s
            && !s.chars().any(char::is_control)
            && plain(s)
    })
}

pub(super) fn valid(request: &Value, result: &Value) -> bool {
    if request["action"] != result["action"]
        || request["operationId"] != result["operationId"]
        || !request["operationId"].as_str().is_some_and(operation)
    {
        return false;
    }
    match request["action"].as_str() {
        Some(NOTE_READ) => {
            size(result, 4)
                && title(&result["title"])
                && result["body"]
                    .as_str()
                    .is_some_and(|s| s.len() <= 16 * 1024 && !s.trim().is_empty() && plain(s))
        }
        Some(NOTE_SEARCH) => {
            size(result, 3)
                && result["titles"].as_array().is_some_and(|titles| {
                    (1..=8).contains(&titles.len())
                        && titles.iter().all(title)
                        && titles
                            .windows(2)
                            .all(|pair| pair[0].as_str() < pair[1].as_str())
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, valid as valid_response};
    use serde_json::json;

    const ID: &str = "9e641041-6e2b-4bf8-9209-ec5c43f3f835";

    #[test]
    fn r254_note_receipts_exclude_selectors_and_refuse_a_different_operation_or_projection() {
        for (name, action) in [("notes-read", NOTE_READ), ("notes-search", NOTE_SEARCH)] {
            let call = |arg: &str| {
                let args =
                    format!("orchestration {name} --lease-stdin --json --operation-id {ID} {arg}")
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                crate::parse_subcommand(&args[1], &args)
            };
            let (wire, request) = call("").unwrap();
            assert_eq!(wire, "domain.execute");
            assert_eq!(request, json!({"action":action,"operationId":ID}));
            assert_eq!(expected(&request), Some(request.clone()));
            for extra in [
                "--title Atlas",
                "--path /tmp/data",
                "--query Atlas",
                "--body abc",
                "--note-id hidden",
                "--tag label",
                "--operation-id other",
            ] {
                assert!(call(extra).is_err());
            }
            let mut item = json!({"operationId":ID,"action":action});
            let check = |r: &Value| {
                valid_response(
                    &request,
                    &json!({"ok":true,"seq":"2","requestId":"r","result":r}),
                    "r",
                )
            };
            if action == NOTE_READ {
                item["title"] = json!("Atlas");
                item["body"] = json!("Plain\ntext");
            } else {
                item["titles"] = json!(["Atlas", "Atlas 周报"]);
            }
            assert!(check(&item));
            let state = json!({"operationId":ID,"action":action,"state":"ready","expiresAtMs":123});
            let envelope = json!({"ok":true,"requestId":"q","seq":"7","result":{"items":[state]}});
            assert!(valid_response(
                &json!({"action":"session.list"}),
                &envelope,
                "q"
            ));
            for (k, v) in [
                ("id", json!("hidden")),
                ("operationId", json!("00000000-0000-4000-8000-000000000000")),
                (
                    "action",
                    json!(if action == NOTE_READ {
                        NOTE_SEARCH
                    } else {
                        NOTE_READ
                    }),
                ),
                ("title", json!("link://s")),
                ("title", json!("中".repeat(86))),
                ("body", json!("a".repeat(16385))),
                ("body", json!(" \n ")),
                ("body", json!("secret\u{202e}")),
                ("body", json!("\x1b[31mtext")),
                ("titles", json!(["a", "a"])),
                ("titles", json!(["b", "a"])),
                ("titles", json!([])),
                (
                    "titles",
                    json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"]),
                ),
                ("titles", json!([3])),
            ] {
                let mut bad = item.clone();
                bad[k] = v;
                assert!(!check(&bad), "{k}");
            }
        }
    }
}
