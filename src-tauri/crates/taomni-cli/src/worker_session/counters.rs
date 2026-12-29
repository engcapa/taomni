//! Exact signed Redis integers. Never coerce a JSON number or accept
//! unreviewed connection data alongside the projected values.
use super::{COUNTERS, Value, key, operation, size};
use std::collections::HashSet;

fn integer(text: &Value) -> bool {
    text.as_str().is_some_and(|s| {
        (1..=20).contains(&s.len()) && s.parse::<i64>().is_ok_and(|n| n.to_string() == s)
    })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    if !size(body, 3)
        || body["action"] != COUNTERS
        || body["operationId"] != expected["operationId"]
        || !body["operationId"].as_str().is_some_and(operation)
    {
        return false;
    }
    let Some(items) = body["counters"].as_array() else {
        return false;
    };
    let mut seen = HashSet::new();
    (1..=16).contains(&items.len())
        && items.iter().all(|row| {
            size(row, 2)
                && key(&row["key"])
                && seen.insert(row["key"].as_str())
                && integer(&row["value"])
        })
}

#[cfg(test)]
mod tests {
    use super::super::{COUNTERS, FLAG, KEYS, expected, valid};
    use serde_json::{Value, json};

    const ID: &str = "fd03405d-70c5-49b5-bc81-621e7129d805";

    fn reply() -> Value {
        json!({"requestId":"current","ok":true,"seq":"1","result":{
            "action":COUNTERS,"operationId":ID,"counters":[
                {"key":"qa:total","value":"9223372036854775807"},
                {"key":"qa:debt","value":"-9223372036854775808"},
                {"key":"qa:empty","value":"0"}]}})
    }

    #[test]
    fn r506_accepts_exact_signed_counters_only_for_the_original_operation_and_request() {
        let request = json!({"action":COUNTERS,"operationId":ID});
        assert_eq!(expected(&request), Some(request.clone()));
        assert!(valid(&request, &reply(), "current"));
        assert!(!valid(&request, &reply(), "other"));
        for action in [FLAG, KEYS] {
            let other = json!({"action":action,"operationId":ID});
            assert!(!valid(&other, &reply(), "current"));
            let mut fake = reply();
            fake["result"]["action"] = json!(action);
            assert!(!valid(&request, &fake, "current"));
        }
        let mut fake = reply();
        fake["result"]["operationId"] = json!(uuid::Uuid::new_v4().to_string());
        assert!(!valid(&request, &fake, "current"));
        let mut fake = reply();
        fake["result"]["host"] = json!("private");
        assert!(!valid(&request, &fake, "current"));
        for field in ["reading", "ready"] {
            let mut state = reply();
            state["result"] =
                json!({"operationId":ID,"action":COUNTERS,"state":field,"expiresAtMs":55});
            assert!(valid(
                &json!({"action":"session.get","operationId":ID}),
                &state,
                "current"
            ));
            state["result"]["counters"] = json!([]);
            assert!(!valid(
                &json!({"action":"session.get","operationId":ID}),
                &state,
                "current"
            ));
        }
    }

    #[test]
    fn r506_refuses_noncanonical_numbers_extra_fields_empty_duplicate_or_excess_keys() {
        let request = json!({"action":COUNTERS,"operationId":ID});
        for value in [
            Value::Null,
            json!(false),
            json!(12),
            json!(""),
            json!("+1"),
            json!("-0"),
            json!("00"),
            json!(" 1"),
            json!("1\n"),
            json!("1.0"),
            json!("1e9"),
            json!("9223372036854775808"),
            json!("-9223372036854775809"),
            json!("0".repeat(1024)),
        ] {
            let mut fake = reply();
            fake["result"]["counters"][1]["value"] = value;
            assert!(!valid(&request, &fake, "current"));
        }
        let list = |n: usize| {
            (0..n)
                .map(|i| json!({"key":format!("a:b{i}"),"value":"1"}))
                .collect::<Vec<_>>()
        };
        for items in [
            json!(list(0)),
            json!(list(17)),
            json!([{"key":"a","value":"1","raw":"private"}]),
            json!([{"key":"a:*","value":"1"}]),
            json!([{"key":"a","value":"1"},{"key":"a","value":"2"}]),
        ] {
            let mut fake = reply();
            fake["result"]["counters"] = items;
            assert!(!valid(&request, &fake, "current"));
        }
        let mut good = reply();
        good["result"]["counters"] = json!(list(16));
        assert!(valid(&request, &good, "current"));
    }
}
