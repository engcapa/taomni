//! The matching Worker may learn only an exact A1 position and a
//! directional change class. Never accept source values or sheet labels.
use super::{Value, size, workbook::position};

pub(super) const ACTION: &str = "viewer.compare_public_xlsx";

pub(super) fn id(raw: &str) -> bool {
    uuid::Uuid::parse_str(raw).is_ok_and(|v| {
        v.to_string() == raw
            && v.get_version_num() == 4
            && v.get_variant() == uuid::Variant::RFC4122
    })
}

fn projection(range: &str, rows: &[Value]) -> Option<()> {
    if range.len() > 21 || !(1..=64).contains(&rows.len()) {
        return None;
    }
    let (first, last) = match range.split_once(':') {
        Some((a, b)) if a != b => (position(a)?, position(b)?),
        Some(_) => return None,
        None => (position(range)?, position(range)?),
    };
    let height = last.0.checked_sub(first.0)? + 1;
    let width = last.1.checked_sub(first.1)? + 1;
    if width > 8 || height > 8 || width * height != rows.len() {
        return None;
    }
    for (n, item) in rows.iter().enumerate() {
        if !size(item, 2)
            || position(item["address"].as_str()?)? != (first.0 + n / width, first.1 + n % width)
            || !matches!(
                item["change"].as_str()?,
                "same" | "added" | "removed" | "typeChanged" | "valueChanged"
            )
        {
            return None;
        }
    }
    Some(())
}

pub(super) fn valid(request: &Value, result: &Value) -> bool {
    size(request, 2)
        && size(result, 4)
        && request["action"] == ACTION
        && result["action"] == ACTION
        && request["operationId"] == result["operationId"]
        && request["operationId"].as_str().is_some_and(id)
        && result["range"]
            .as_str()
            .zip(result["differences"].as_array())
            .is_some_and(|(range, rows)| projection(range, rows).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as verify, workbook::CELLS};
    use serde_json::json;
    const ID: &str = "aac0087c-c3dd-4d9b-863b-d084732117a1";
    const COMMAND: &str = "workbook-differences";
    fn args(flags: &str) -> Option<Value> {
        let items = format!("orchestration {COMMAND} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, request) = crate::parse_subcommand(COMMAND, &items).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(request)
    }
    fn claim() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn result() -> Value {
        json!({"requestId":"current","ok":true,"seq":"1","result":{
            "action":ACTION,"operationId":ID,"range":"Z1:AA3",
            "differences":[{"address":"Z1","change":"same"},{"address":"AA1","change":"added"},
            {"address":"Z2","change":"removed"},{"address":"AA2","change":"typeChanged"},
            {"address":"Z3","change":"valueChanged"},{"address":"AA3","change":"same"}]}})
    }
    #[test]
    fn r916_cli_workbook_differences_only_accepts_the_assigned_operation_and_stdin_lease() {
        assert!(supports(COMMAND));
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        let request = args(&flags).unwrap();
        assert_eq!(request, claim());
        assert_eq!(expected(&request), Some(claim()));
        for extra in [
            "--file book.xlsx",
            "--range A1",
            "--sheet 1",
            "--baseline 2",
            "--candidate 3",
            "--address Z1",
            "--cells",
            "--destination tmp",
            "--view raw",
            "--retry-request old",
            "--json",
            "--lease-stdin",
        ] {
            assert!(args(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for before in ["--json", "--lease-stdin", ID] {
            assert!(args(&flags.replace(before, "")).is_none());
        }
        assert!(args(&flags.replace("-4d9b-", "-1d9b-")).is_none());
        assert!(args(&flags.replace("-863b-", "-f63b-")).is_none());
        assert!(args(&flags.replace(ID, &ID.to_uppercase())).is_none());
    }
    #[test]
    fn r916_cli_differences_validate_every_coordinate_kind_and_sanitized_field_before_delivery() {
        let request = claim();
        let output = result();
        assert!(verify(&request, &output, "current"));
        for problem in 0..19 {
            let mut bad = result();
            let body = &mut bad["result"];
            match problem {
                0 => body["differences"][1]["address"] = json!("Z1"),
                1 => body["differences"][1]["address"] = json!("AA01"),
                2 => body["differences"][1]["change"] = json!("other"),
                3 => body["differences"][5]["value"] = json!("private"),
                4 => body["differences"][4]["sheet"] = json!("Inventory"),
                5 => body["differences"][0]["address"] = json!("z1"),
                6 => body["differences"].as_array_mut().unwrap().reverse(),
                7 => body["differences"] = json!([]),
                8 => body["before"] = json!([]),
                9 => body["file"] = json!("report.xlsx"),
                10 => body["action"] = json!(CELLS),
                11 => body["range"] = json!("Z1:AA4"),
                12 => body["range"] = json!("XFE1:XFF3"),
                13 => body["range"] = json!("Z1:Z1"),
                14 => body["range"] = json!("AA3:Z1"),
                15 => body["range"] = json!("Z1:AA3:A2"),
                16 => body["operationId"] = json!(uuid::Uuid::new_v4().to_string()),
                17 => body["differences"][1]["change"] = Value::Null,
                _ => bad["debug"] = json!("unexpected"),
            }
            assert!(!verify(&request, &bad, "current"), "{problem}");
        }
        let mut limits = result();
        let grid = (0u8..64)
            .map(|n| json!({"address":format!("{}{}",char::from(b'A'+n%8),1+n/8),"change":"same"}))
            .collect::<Vec<_>>();
        limits["result"]["differences"] = json!(grid);
        limits["result"]["range"] = json!("A1:H8");
        assert!(verify(&request, &limits, "current"));
        limits["result"]["range"] = json!("A1:D16");
        assert!(!verify(&request, &limits, "current"));
        limits["result"]["range"] = json!("XFD1048576");
        limits["result"]["differences"] = json!([{"address":"XFD1048576","change":"valueChanged"}]);
        assert!(verify(&request, &limits, "current"));
    }
    #[test]
    fn r916_cli_grouped_workbook_comparison_is_not_an_ordinary_range_or_a_status_projection() {
        let one = json!({"action":CELLS,"operationId":ID});
        let get = json!({"action":"session.get","operationId":ID});
        let list = json!({"action":"session.list"});
        for request in [&one, &get, &list] {
            assert!(!verify(request, &result(), "current"));
        }
        let mut status = result();
        status["result"] =
            json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":123});
        assert!(verify(&get, &status, "current"));
        assert!(!verify(&claim(), &status, "current"));
        let row = status["result"].clone();
        status["result"] = json!({"items":[row]});
        assert!(verify(&list, &status, "current"));
        status["result"] = json!({"action":CELLS,"operationId":ID,"range":"B2",
            "cells":[{"address":"B2","kind":"boolean","value":"true"}]});
        assert!(verify(&one, &status, "current"));
        assert!(!verify(&claim(), &status, "current"));
    }
}
