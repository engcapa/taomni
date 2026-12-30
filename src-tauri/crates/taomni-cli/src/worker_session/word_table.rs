//! An original Worker may claim a ready public Word table rectangle.
//! No file, table ordinal, owner metadata or transport capability follows.
use super::{Value, differences::id, size, workbook};

pub(super) const ACTION: &str = "viewer.read_public_docx_table";

fn clean<'a>(cells: impl Iterator<Item = &'a Value>) -> Option<()> {
    let mut joined = String::new();
    let mut previous = String::new();
    for cell in cells {
        let s = cell["value"].as_str()?;
        let plain: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        if plain.is_empty() {
            continue;
        }
        previous.push_str(&plain);
        if previous.as_bytes().windows(24).any(|span| {
            span.iter()
                .all(|c| c.is_ascii_alphanumeric() || b"_+=/-".contains(c))
        }) || previous.chars().any(|c| {
            matches!(
                c,
                '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{fff9}'..='\u{fffb}'
            )
        }) {
            return None;
        }
        previous = plain;
        joined.extend(
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .map(|c| c.to_ascii_lowercase()),
        );
    }
    let mut digits = 0;
    for c in joined.chars() {
        digits = if c.is_numeric() { digits + 1 } else { 0 };
        if digits >= 8 {
            return None;
        }
    }
    (![
        "password",
        "passcode",
        "passphrase",
        "passwd",
        "bearer",
        "token",
        "secret",
        "credential",
        "privatekey",
        "accesskey",
        "apikey",
        "authorization",
        "密钥",
        "密码",
        "验证码",
        "令牌",
        "口令",
    ]
    .iter()
    .any(|word| joined.contains(*word)))
    .then_some(())
}

fn projection(range: &str, cells: &[Value]) -> Option<()> {
    workbook::projection(range, cells)?;
    let (_, first) = workbook::position(cells.first()?["address"].as_str()?)?;
    let (row, last) = workbook::position(cells.last()?["address"].as_str()?)?;
    if row > 256
        || last > 32
        || cells
            .iter()
            .any(|cell| !matches!(cell["kind"].as_str(), Some("text" | "blank")))
    {
        return None;
    }
    let width = last.checked_sub(first)? + 1;
    clean(cells.iter())?;
    for col in 0..width {
        clean(cells.iter().skip(col).step_by(width))?;
    }
    Some(())
}

pub(super) fn valid(request: &Value, result: &Value) -> bool {
    size(request, 2)
        && size(result, 4)
        && request["action"] == ACTION
        && result["action"] == ACTION
        && request["operationId"].as_str().is_some_and(id)
        && request["operationId"] == result["operationId"]
        && result["range"]
            .as_str()
            .zip(result["cells"].as_array())
            .is_some_and(|(range, cells)| projection(range, cells).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as verify, workbook::CELLS};
    use serde_json::json;
    const ID: &str = "aac0087c-c3dd-4d9b-863b-d084732117a1";
    const COMMAND: &str = "word-table-cells";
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
    fn sample() -> Value {
        json!({"action":ACTION,"operationId":ID,"range":"AE255:AF256","cells":[
            {"address":"AE255","kind":"text","value":"Pilot"},
            {"address":"AF255","kind":"blank","value":""},
            {"address":"AE256","kind":"text","value":"Ready"},
            {"address":"AF256","kind":"text","value":"上海"}]})
    }
    fn wire(result: Value) -> Value {
        json!({"requestId":"current","ok":true,"seq":"1","result":result})
    }
    #[test]
    fn r1036_cli_word_table_requires_stdin_and_a_single_current_operation() {
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert!(supports(COMMAND));
        assert_eq!(args(&flags), Some(claim()));
        assert_eq!(expected(&claim()), Some(claim()));
        for extra in [
            "--table 1",
            "--range B2",
            "--path input.docx",
            "--file input.docx",
            "--view public",
            "--retry-request old",
            "--review old",
            "--operation-id again",
            "--destination preview",
            "--lease-stdin",
            "--json",
        ] {
            assert!(args(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for omit in ["--json", "--lease-stdin", ID] {
            assert!(args(&flags.replace(omit, "")).is_none());
        }
        assert!(args(&flags.replace(ID, &ID.to_uppercase())).is_none());
        assert!(args(&flags.replace("-4d9b-", "-1d9b-")).is_none());
        assert!(args(&flags.replace("-863b-", "-f63b-")).is_none());
    }
    #[test]
    fn r1036_cli_word_table_rejects_private_fields_status_and_borrowed_responses() {
        assert!(verify(&claim(), &wire(sample()), "current"));
        assert!(!verify(&claim(), &wire(sample()), "previous"));
        for key in [
            "digest",
            "table",
            "file",
            "review",
            "subscriptionId",
            "context",
            "path",
            "sheet",
        ] {
            let mut body = sample();
            body[key] = json!(1);
            assert!(!verify(&claim(), &wire(body), "current"));
        }
        let list = json!({"action":"session.list"});
        let get = json!({"action":"session.get","operationId":ID});
        let status = json!({"action":ACTION,"operationId":ID,"state":"ready","expiresAtMs":81});
        assert!(verify(&list, &wire(json!({"items":[status]})), "current"));
        assert!(verify(&get, &wire(status.clone()), "current"));
        assert!(!verify(&claim(), &wire(status), "current"));
        assert!(!verify(&get, &wire(sample()), "current"));
        assert!(!verify(
            &list,
            &wire(json!({"items":[sample()]})),
            "current"
        ));
        for action in [
            CELLS,
            super::super::differences::ACTION,
            "viewer.read_docx_table",
        ] {
            let other = json!({"action":action,"operationId":ID});
            assert!(!valid(&other, &sample()));
            let mut body = sample();
            body["action"] = json!(action);
            assert!(!valid(&claim(), &body));
        }
        let mut other = sample();
        other["operationId"] = json!("8d126053-214a-4f84-af93-3c17bd58ce21");
        assert!(!valid(&claim(), &other));
    }
    #[test]
    fn r1036_cli_word_table_checks_geometry_text_and_split_sensitive_fragments() {
        for pos in ["AG1", "A257", "B01", "b2", "AE255:AE255"] {
            let bad = json!({"action":ACTION,"operationId":ID,"range":pos,
                 "cells":[{"address":pos,"kind":"text","value":"ok"}]});
            assert!(!valid(&claim(), &bad));
        }
        for problem in 0..12 {
            let mut bad = sample();
            let cells = &mut bad["cells"];
            match problem {
                0 => cells[1]["address"] = json!("AE255"),
                1 => cells.as_array_mut().unwrap().reverse(),
                2 => cells[0] = json!({"address":"AE255","kind":"number","value":"1"}),
                3 => cells[1]["value"] = json!("hidden"),
                4 => cells[2]["value"] = json!("=A1"),
                5 => cells[0]["value"] = json!("link@example.invalid"),
                6 => cells[0]["value"] = json!("A".repeat(24)),
                7 => cells[2]["value"] = json!("ok\u{202e}"),
                8 => cells[0]["value"] = json!("測".repeat(86)),
                9 => {
                    cells[0]["value"] = json!("pass");
                    cells[2]["value"] = json!("word");
                }
                10 => {
                    cells[0]["value"] = json!("1234");
                    cells[2]["value"] = json!("5678");
                }
                _ => {
                    cells[1] = json!({"address":"AF255","kind":"text","value":"API"});
                    cells[3]["value"] = json!("k e y");
                }
            }
            assert!(!valid(&claim(), &bad), "{problem}");
        }
    }
}
