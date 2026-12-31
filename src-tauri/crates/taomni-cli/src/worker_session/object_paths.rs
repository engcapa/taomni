//! One opaque selection operation. The user and the host retain the
//! endpoint, key, exact version, private member paths and route.
use super::{Value, foreign_key::id, json, object_fields, size};
use std::collections::HashSet;

pub(super) const ACTION: &str = "storage.read_paths";

pub(super) fn request(operation: &str, flags: &HashSet<&str>) -> Option<Value> {
    (id(operation)
        && flags.contains("--lease-stdin")
        && flags.contains("--json")
        && !flags.contains("--retry-request"))
    .then(|| json!({"operationId":operation,"action":ACTION}))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(items) = body["fields"].as_array() else {
        return false;
    };
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 3)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && (1..=16).contains(&items.len())
        && items.iter().all(|item| {
            size(item, 2)
                && item["name"].as_str().is_some_and(object_fields::allowed)
                && (item["value"].is_boolean()
                    || item["value"]
                        .as_i64()
                        .is_some_and(|v| v.unsigned_abs() <= 9_007_199_254_740_991))
        })
        && items
            .windows(2)
            .all(|pair| pair[0]["name"].as_str() < pair[1]["name"].as_str())
}

#[cfg(test)]
mod tests {
    use super::{ACTION, Value, json};
    use crate::worker_session::{expected, supports, valid};

    const ID: &str = "7780b2df-773e-4481-8225-1888a50a69c2";
    fn parse(arguments: &str) -> Option<Value> {
        let args = format!("orchestration object-paths {arguments}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, params) = crate::parse_subcommand("object-paths", &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(params)
    }
    fn request() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn public() -> Value {
        json!([{"name":"build_count","value":-9007199254740991i64},{"name":"ready","value":true}])
    }
    fn answer() -> Value {
        json!({"ok":true,"requestId":"pick","seq":"12","result":{
            "action":ACTION,"operationId":ID,"fields":public()
        }})
    }

    #[test]
    fn r1156_cli_object_paths_only_accepts_the_original_lease_and_one_opaque_operation() {
        let args = format!("--json --lease-stdin --operation-id {ID}");
        assert!(supports("object-paths"));
        assert_eq!(parse(&args), Some(request()));
        assert_eq!(expected(&request()), Some(request()));
        for field in ["--json", "--lease-stdin", ID, "--operation-id"] {
            assert!(parse(&args.replace(field, "")).is_none());
        }
        for token in [
            "--key x",
            "--path a.b",
            "--paths x",
            "--fields x",
            "--target x",
            "--etag x",
            "--version-id x",
            "--provider x",
            "--proxy x",
            "--token x",
            "--object-fields",
            "--retry-request 1",
            "--json",
            "--lease-stdin",
            "--operation-id 6c665e22-11cb-455e-86ab-9ab45cf925bb",
        ] {
            assert!(parse(&format!("{args} {token}")).is_none(), "{token}");
        }
        for wrong in [
            ID.to_uppercase(),
            ID.replace("4481", "5481"),
            ID.replace("8225", "1225"),
        ] {
            assert!(parse(&args.replace(ID, &wrong)).is_none());
        }
    }

    #[test]
    fn r1156_cli_object_paths_matches_the_exact_action_receipt_and_transport_envelope() {
        assert!(valid(&request(), &answer(), "pick"));
        assert!(!valid(&request(), &answer(), "another"));
        for (field, value) in [
            ("action", json!("storage.read_fields")),
            ("operationId", json!(ID.replace("7780", "6780"))),
            ("etag", json!("other")),
            ("versionId", json!("one")),
            ("key", json!("other")),
            ("targetRef", json!("id")),
            ("url", json!("url")),
            ("secret", json!("bearer")),
        ] {
            let mut bad = answer();
            bad["result"][field] = value;
            assert!(!valid(&request(), &bad, "pick"));
        }
        let mut wrong = request();
        wrong["path"] = json!(["build", "units"]);
        assert!(!valid(&wrong, &answer(), "pick"));
        let old = json!({"operationId":ID,"action":"storage.read_fields"});
        assert!(!valid(&old, &answer(), "pick"));
    }

    #[test]
    fn r1156_cli_object_paths_excludes_unapproved_fields_and_noncanonical_scalars() {
        for wrong in [
            json!([]),
            json!([{"name":"secret","value":1}]),
            json!([{"name":"proto__type","value":1}]),
            json!([{"name":"build.count","value":1}]),
            json!([{"name":"count","value":null}]),
            json!([{"name":"count","value":1.5}]),
            json!([{"name":"count","value":"1"}]),
            json!([{"name":"count","value":9007199254740992u64}]),
            json!([{"name":"count","value":true,"segments":["a","b"]}]),
            json!([{"name":"count","value":{"type":"integer"}}]),
            json!([public()[1], public()[0]]),
            json!([public()[0], public()[0]]),
        ] {
            let mut bad = answer();
            bad["result"]["fields"] = wrong;
            assert!(!valid(&request(), &bad, "pick"));
        }
        let mut group = answer();
        group["result"]["fields"] = json!(
            (0..16)
                .map(|i| json!({"name":format!("test_{i:02}"),"value":false}))
                .collect::<Vec<_>>()
        );
        assert!(valid(&request(), &group, "pick"));
        group["result"]["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"test_16","value":true}));
        assert!(!valid(&request(), &group, "pick"));
    }
}
