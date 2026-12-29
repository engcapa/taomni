// The host checks the selected origin, prefix and live grant. The consumer
// additionally makes sure only the promised bounded projection is printed.
use super::{OBJECT_LIST, Value, operation, size};

fn relative_name(s: &str) -> bool {
    (1..=512).contains(&s.len())
        && s.split('/').all(|part| {
            (1..=128).contains(&part.len())
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let (Some(items), Some(pages)) = (body["items"].as_array(), body["pages"].as_u64()) else {
        return false;
    };
    size(body, 5)
        && body["action"] == OBJECT_LIST
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["hasMore"].is_boolean()
        && (1..=4).contains(&pages)
        && items.len() <= pages as usize * 8
        && items.iter().all(|v| {
            size(v, 2)
                && v["name"].as_str().is_some_and(relative_name)
                && v["bytes"]
                    .as_u64()
                    .is_some_and(|n| n <= 5 * 1024 * 1024 * 1024 * 1024u64)
        })
        && items
            .windows(2)
            .all(|w| w[0]["name"].as_str() < w[1]["name"].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, valid as valid_response};
    use serde_json::json;
    const ID: &str = "9e641041-6e2b-4bf8-9209-ec5c43f3f835";

    #[test]
    fn r235_list_accepts_no_prefix_cursor_or_credentials_and_displays_only_a_bounded_projection() {
        let call = |extra: &str| {
            let args = format!(
                "orchestration object-list --lease-stdin --json --operation-id {ID} {extra}"
            )
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
            crate::parse_subcommand(&args[1], &args)
        };
        let (action, params) = call("").unwrap();
        assert_eq!(action, "domain.execute");
        assert_eq!(params, json!({"action":OBJECT_LIST,"operationId":ID}));
        assert_eq!(expected(&params), Some(params.clone()));
        for arg in [
            "--marker hidden",
            "--max-keys 32",
            "--prefix abc",
            "--url https://invalid",
            "--token abc",
            "--bucket public",
        ] {
            assert!(call(arg).is_err());
        }
        let body = json!({"action":OBJECT_LIST,"operationId":ID,"pages":2,"hasMore":true,
            "items":[{"name":"a.txt","bytes":0},{"name":"sub/file-02","bytes":3}]});
        let answer = |value: &Value| json!({"ok":true,"seq":"2","requestId":"ok","result":value});
        assert!(valid_response(&params, &answer(&body), "ok"));
        assert!(!valid_response(&params, &answer(&body), "other"));
        let mut empty = body.clone();
        empty["items"] = json!([]);
        empty["hasMore"] = json!(false);
        assert!(valid_response(&params, &answer(&empty), "ok"));
        for (key, value) in [
            ("action", json!("storage.object_size")),
            ("operationId", json!("other")),
            ("marker", json!("private")),
            ("pages", json!(0)),
            ("pages", json!(5)),
            ("hasMore", json!("true")),
            ("items", json!([body["items"][1], body["items"][0]])),
            ("items", json!([body["items"][0], body["items"][0]])),
            (
                "items",
                json!(
                    (0..17)
                        .map(|n| json!({"name":format!("k{n:02}"),"bytes":2}))
                        .collect::<Vec<_>>()
                ),
            ),
        ] {
            let mut wrong = body.clone();
            wrong[key] = value;
            assert!(!valid_response(&params, &answer(&wrong), "ok"));
        }
        for (key, value) in [
            ("bytes", json!(-1)),
            ("bytes", json!(5_497_558_138_881u64)),
            ("bytes", json!("1")),
            ("name", json!("../outside")),
            ("name", json!("a//b")),
            ("name", json!("/outside")),
            ("name", json!("a#b")),
            ("name", json!("a/.hidden")),
            ("name", json!("a%2Fb")),
            ("name", json!("a\nb")),
            ("name", json!("a".repeat(129))),
            ("token", json!("abc")),
        ] {
            let mut wrong = body.clone();
            wrong["items"][0][key] = value;
            assert!(!valid_response(&params, &answer(&wrong), "ok"));
        }
        let status =
            json!({"state":"ready","operationId":ID,"action":OBJECT_LIST,"expiresAtMs":99});
        assert!(valid_response(
            &json!({"action":"session.get","operationId":ID}),
            &answer(&status),
            "ok"
        ));
        assert!(valid_response(
            &json!({"action":"session.list"}),
            &answer(&json!({"items":[status]})),
            "ok"
        ));
    }
}
