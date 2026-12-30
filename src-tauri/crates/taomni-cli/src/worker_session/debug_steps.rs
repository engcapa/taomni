//! A single lease-bound read. The worker chooses only an operation id,
//! never a count, a line, an expression or a partial result.
use super::{Value, debug, identifier, size};

pub(super) const VIEW: &str = "debugSteps";

pub(super) fn status(item: &Value) -> bool {
    item["view"] == VIEW
        && item["action"] == debug::ACTION
        && item["operationId"].as_str().is_some_and(debug::id)
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(count) = body["stepCount"].as_u64().filter(|n| (2..=4).contains(n)) else {
        return false;
    };
    let Some(stops) = body["stops"]
        .as_array()
        .filter(|s| s.len() == count as usize + 1)
    else {
        return false;
    };
    let Some(line) = stops[0]["line"].as_u64().filter(|n| (3..=126).contains(n)) else {
        return false;
    };
    size(expected, 3)
        && status(expected)
        && size(body, 6)
        && status(body)
        && body["operationId"] == expected["operationId"]
        && line + count <= 127
        && identifier(&body["variable"])
        && body["variable"].as_str().is_some_and(|s| s.len() <= 31)
        && stops.iter().enumerate().all(|(i, item)| {
            size(item, 2)
                && item["line"] == line + i as u64
                && item["value"]
                    .as_i64()
                    .is_some_and(|v| i32::try_from(v).is_ok())
        })
}

#[cfg(test)]
mod tests {
    use super::super::{expected, parse, supports, valid as answer};
    use super::*;
    use serde_json::json;
    const ID: &str = "d25ae574-7f46-4077-9ad5-c7d20da31f4f";
    const COMMAND: &str = "debug-steps-result";

    fn query() -> Value {
        json!({"action":"dap.start","operationId":ID,"view":"debugSteps"})
    }

    fn receipt(result: Value) -> Value {
        json!({"requestId":"id","seq":"17","ok":true,"result":result})
    }

    fn sample(n: u32) -> Value {
        let stops = (0..=n)
            .map(|i| json!({"line":i+3,"value":if i==0 {i32::MIN}else{i32::MAX}}))
            .collect::<Vec<_>>();
        json!({"action":"dap.start","operationId":ID,"view":"debugSteps","variable":"result_1","stepCount":n,"stops":stops})
    }

    #[test]
    fn r996_multistep_result_is_a_distinct_one_use_cli_request_without_execution_inputs() {
        assert!(supports(COMMAND));
        let args = format!("orchestration {COMMAND} --lease-stdin --operation-id {ID} --json");
        let read = |s: &str| {
            parse(
                COMMAND,
                &s.split_whitespace().map(str::to_owned).collect::<Vec<_>>(),
            )
        };
        let (method, params) = read(&args).unwrap();
        assert_eq!(method, "domain.execute");
        assert_eq!(params, query());
        assert_eq!(expected(&params), Some(query()));
        for suffix in [
            "--line 4",
            "--expression x",
            "--count 2",
            "--variable n",
            "--step-count 2",
            "--retry-request key",
            "--lease-stdin",
            "--json",
            "--view publicHeader",
            "--pid 1",
            "--operation-id bad",
        ] {
            assert!(read(&format!("{args} {suffix}")).is_err(), "{suffix}");
        }
        for invalid in [
            args.replace("--json", ""),
            args.replace("--lease-stdin", ""),
            args.replace(ID, &ID.to_uppercase()),
            args.replace("-4077-", "-5077-"),
            args.replace("-9ad5-", "-0ad5-"),
        ] {
            assert!(read(&invalid).is_err());
        }
    }

    #[test]
    fn r996_each_stop_has_one_canonical_integer_and_a_bounded_adjacent_location() {
        for n in 2..=4 {
            assert!(answer(&query(), &receipt(sample(n)), "id"));
        }
        for n in [0, 1, 5] {
            assert!(!answer(&query(), &receipt(sample(n)), "id"));
        }
        let mut last = sample(2);
        for (i, item) in last["stops"].as_array_mut().unwrap().iter_mut().enumerate() {
            item["line"] = json!(125 + i);
        }
        assert!(answer(&query(), &receipt(last), "id"));
        for (key, bad) in [
            (
                "/operationId",
                json!("00000000-0000-4000-a000-000000000000"),
            ),
            ("/action", json!("dap.evaluate")),
            ("/view", json!("publicHeaders")),
            ("/stepCount", json!(2)),
            ("/variable", json!("count++")),
            ("/variable", json!("a".repeat(32))),
            ("/stops/0/line", json!(2)),
            ("/stops/1/line", json!(3)),
            ("/stops/3/line", json!(5)),
            ("/stops/4/line", json!(128)),
            ("/stops/0/value", json!("-1")),
            ("/stops/2/value", json!(-2147483649_i64)),
            ("/stops/4/value", json!(2147483648_i64)),
            ("/stops/4/value", json!(1.1)),
            ("/stops/2", json!({"line":5,"value":5,"source":"/secret"})),
        ] {
            let mut bad_sample = sample(4);
            *bad_sample.pointer_mut(key).unwrap() = bad;
            assert!(!answer(&query(), &receipt(bad_sample), "id"), "{key}");
        }
        let mut extra = sample(3);
        extra["expression"] = json!("x");
        assert!(!answer(&query(), &receipt(extra), "id"));
    }

    #[test]
    fn r996_single_step_and_batch_receipts_never_substitute_and_status_has_no_values() {
        let single = json!({"action":"dap.start","operationId":ID});
        let pair = json!({"operationId":ID,"action":"dap.start","variable":"x","line":3,"nextLine":4,"before":2,"after":4});
        assert!(answer(&single, &receipt(pair.clone()), "id"));
        assert!(!answer(&query(), &receipt(pair), "id"));
        assert!(!answer(&single, &receipt(sample(3)), "id"));
        assert!(!answer(&query(), &receipt(sample(3)), "other"));
        let mut extra = query();
        extra["line"] = json!(3);
        assert!(!answer(&extra, &receipt(sample(3)), "id"));
        let get = json!({"action":"session.get","operationId":ID});
        let mut row = query();
        row["expiresAtMs"] = json!(7);
        row["state"] = json!("ready");
        assert!(answer(&get, &receipt(row.clone()), "id"));
        let list = json!({"action":"session.list"});
        assert!(answer(&list, &receipt(json!({"items":[row]})), "id"));
        for (key, bad) in [
            ("sample", sample(3)),
            ("action", json!("lsp.definition")),
            ("view", json!("publicHeaders")),
            ("operationId", json!("00000000-0000-5000-a000-000000000000")),
            ("stops", json!([])),
        ] {
            let mut modified = row.clone();
            modified[key] = bad;
            assert!(
                !answer(&list, &receipt(json!({"items":[modified]})), "id"),
                "{key}"
            );
        }
    }
}
