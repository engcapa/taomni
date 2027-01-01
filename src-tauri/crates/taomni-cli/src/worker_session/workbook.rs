//! Only the reviewed, row-major rectangle may pass. The CLI never
//! accepts a file name, worksheet, selector, approval or delivery target.
use super::{Value, operation, size};

pub(super) const CELLS: &str = "viewer.read_public_xlsx";

pub(super) fn position(text: &str) -> Option<(usize, usize)> {
    if !(2..=10).contains(&text.len()) || !text.is_ascii() {
        return None;
    }
    let split = text.bytes().take_while(u8::is_ascii_uppercase).count();
    if !(1..=3).contains(&split) {
        return None;
    }
    let column = text[..split]
        .bytes()
        .fold(0, |n, b| n * 26 + usize::from(b - b'A' + 1));
    let row = text[split..].parse::<usize>().ok()?;
    ((1..=1048576).contains(&row) && column <= 16384 && row.to_string() == text[split..])
        .then_some((row, column))
}
fn decimal(text: &str) -> bool {
    let s = text.strip_prefix('-').unwrap_or(text);
    let (digits, decimal) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    !digits.is_empty()
        && (digits == "0" || !digits.starts_with('0'))
        && digits.bytes().all(|b| b.is_ascii_digit())
        && decimal.is_none_or(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        && digits.len() + decimal.map_or(0, str::len) <= 15
}
fn literal(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !s.trim().is_empty()
        && !s.trim_start().starts_with(['=', '+', '-', '@'])
        && !s.contains([
            '<', '>', '@', '\\', '/', ':', '%', '`', '|', '\u{3008}', '\u{3009}',
        ])
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(c,
            '\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|
            '\u{feff}'|'\u{ff01}'..='\u{ff5e}')
        })
        && ![
            "www.",
            "api_key",
            "api-key",
            "apikey",
            "password",
            "passcode",
            "passphrase",
            "bearer",
            "token",
            "credential",
            "secret",
            "密钥",
            "密码",
            "验证码",
            "口令",
            "令牌",
        ]
        .iter()
        .any(|p| lower.contains(*p))
}

// Both public XLSX and DOCX results must pass this text check. Retain
// blank positions for column selection and never concatenate typed numbers.
fn clean_text<'a>(cells: impl Iterator<Item = &'a Value>) -> Option<()> {
    let mut joined = String::new();
    let mut previous = String::new();
    for cell in cells.filter(|cell| cell["kind"] == "text") {
        let s = cell["value"].as_str()?;
        let plain: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        if plain.is_empty() {
            continue;
        }
        previous.push_str(&plain);
        if !literal(&previous)
            || previous.as_bytes().windows(24).any(|span| {
                span.iter()
                    .all(|c| c.is_ascii_alphanumeric() || b"_+=/-".contains(c))
            })
            || previous.chars().any(|c| {
                matches!(
                    c,
                    '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{fff9}'..='\u{fffb}'
                )
            })
        {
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

pub(super) fn projection(range: &str, values: &[Value]) -> Option<()> {
    if range.len() > 21 {
        return None;
    }
    let (first, last) = match range.split_once(':') {
        Some((a, b)) if a != b => (position(a)?, position(b)?),
        Some(_) => return None,
        None => (position(range)?, position(range)?),
    };
    let height = last.0.checked_sub(first.0)? + 1;
    let width = last.1.checked_sub(first.1)? + 1;
    if height > 8 || width > 8 || values.len() != height * width {
        return None;
    }
    let mut total = 0;
    for (i, item) in values.iter().enumerate() {
        let value = item["value"].as_str()?;
        let pos = position(item["address"].as_str()?)?;
        if !size(item, 3)
            || value.len() > 256
            || pos != (first.0 + i / width, first.1 + i % width)
            || value
                .as_bytes()
                .windows(8)
                .any(|w| w.iter().all(u8::is_ascii_digit))
        {
            return None;
        }
        total += value.len();
        match item["kind"].as_str()? {
            "number" if decimal(value) => {}
            "boolean" if matches!(value, "true" | "false") => {}
            "text" if literal(value) => {}
            "blank" if value.is_empty() => {}
            _ => return None,
        }
    }
    if !(1..=4096).contains(&total) {
        return None;
    }
    clean_text(values.iter())?;
    for col in 0..width {
        clean_text(values.iter().skip(col).step_by(width))?;
    }
    Some(())
}
pub(super) fn valid(request: &Value, result: &Value) -> bool {
    size(request, 2)
        && size(result, 4)
        && request["action"] == CELLS
        && result["action"] == CELLS
        && request["operationId"] == result["operationId"]
        && request["operationId"].as_str().is_some_and(operation)
        && result["range"]
            .as_str()
            .zip(result["cells"].as_array())
            .is_some_and(|(r, c)| projection(r, c).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, valid as validate};
    use serde_json::json;
    const ID: &str = "7cb317a6-bf98-4ef4-9f28-3f329037091f";
    fn invoke(extra: &str) -> std::result::Result<(&'static str, Value), (&'static str, String)> {
        let args = format!(
            "orchestration workbook-cells --lease-stdin --json --operation-id {ID} {extra}"
        )
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        crate::parse_subcommand(&args[1], &args)
    }
    fn sample() -> Value {
        json!({"action":CELLS,"operationId":ID,"range":"Z1:AA2","cells":[
            {"address":"Z1","kind":"blank","value":""},
            {"address":"AA1","kind":"text","value":"上海"},
            {"address":"Z2","kind":"number","value":"-12.5"},
            {"address":"AA2","kind":"boolean","value":"true"}
        ]})
    }
    #[test]
    fn r701_workbook_worker_accepts_only_an_operation_id_and_current_typed_receipts() {
        let (wire, request) = invoke("").unwrap();
        assert_eq!(wire, "domain.execute");
        assert_eq!(request, json!({"action":CELLS,"operationId":ID}));
        assert_eq!(expected(&request), Some(request.clone()));
        for extra in [
            "--operation-id again",
            "--review stale",
            "--range A1",
            "--sheet Inventory",
            "--path /tmp/input",
            "--public",
            "--dispatch-id d",
            "--send",
            "--bytes 8",
        ] {
            assert!(invoke(extra).is_err());
        }
        let state = json!({"action":CELLS,"operationId":ID,"state":"ready","expiresAtMs":123});
        let body = |data: Value| json!({"ok":true,"seq":"2","requestId":"r","result":data});
        assert!(validate(
            &json!({"action":"session.list"}),
            &body(json!({"items":[state]})),
            "r"
        ));
        assert!(validate(
            &json!({"action":"session.get","operationId":ID}),
            &body(state),
            "r"
        ));
        let result = sample();
        assert!(validate(&request, &body(result.clone()), "r"));
        for (k, v) in [
            ("operationId", json!("00000000-0000-4000-8000-000000000000")),
            ("action", json!("viewer.read_xlsx")),
            ("file", json!("quarterly.xlsx")),
            ("sheet", json!("Inventory")),
            ("digest", json!("f".repeat(64))),
            ("review", json!(ID)),
            ("range", json!("A1:B2")),
            ("range", json!("Z1:AA9")),
            ("range", json!("Z1:Z1")),
            ("range", json!("Z1:Z0")),
            ("range", json!("Z1:AA02")),
            ("range", json!("Z1:AA2:AA2")),
            ("range", json!("Z1:XFE2")),
        ] {
            let mut bad = result.clone();
            bad[k] = v;
            assert!(!validate(&request, &body(bad), "r"), "{k}");
        }
    }
    #[test]
    fn r701_workbook_cli_withholds_aliases_duplicate_cells_and_untrusted_payloads() {
        let (_, request) = invoke("").unwrap();
        let mut result = sample();
        let original = result["cells"][1].clone();
        for (k, value) in [
            ("address", json!("Z1")),
            ("address", json!("AA01")),
            ("address", json!("aa1")),
            ("value", json!("=A1")),
            ("kind", json!("formula")),
            ("value", json!("https://example.invalid")),
            ("value", json!("\u{202e}abc")),
            ("value", json!("abc@example.invalid")),
            ("value", json!("A".repeat(257))),
            ("value", json!("12345678")),
            ("token", json!("not permitted")),
            ("value", json!("api-key")),
        ] {
            result["cells"][1] = original.clone();
            result["cells"][1][k] = value;
            assert!(!valid(&request, &result), "{k}");
        }
        let mut result = sample();
        for v in ["-0x01", "0.", "1.0e3", "1.00.1", "+1", "-", "12.", "01.2"] {
            result["cells"][2]["value"] = json!(v);
            assert!(!valid(&request, &result));
        }
        let mut result = sample();
        result["cells"].as_array_mut().unwrap().pop();
        assert!(!valid(&request, &result));
        result["cells"] = json!([{"address":"XFD1048576","kind":"blank","value":""}]);
        result["range"] = json!("XFD1048576");
        assert!(!valid(&request, &result));
        result["cells"][0] = json!({"address":"XFD1048576","kind":"text","value":"Report"});
        assert!(valid(&request, &result));
    }

    #[test]
    fn r1996_public_xlsx_rejects_fragmented_text_and_preserves_typed_cells() {
        let (_, request) = invoke("").unwrap();
        let check = |result| {
            validate(
                &request,
                &json!({"ok":true,"seq":"1","requestId":"r","result":result}),
                "r",
            )
        };
        let mut result = sample();
        assert!(check(result.clone()));
        result["range"] = json!("Z1:AA3");
        let positions = ["Z1", "AA1", "Z2", "AA2", "Z3", "AA3"];
        for values in [
            ["P a", "s.s", "Wo_rd", "A", "B", "C"],
            ["验", "", "证", "码", "A", "B"],
            ["ac", "East", "cess", "planned", "key", "West"],
            ["12", "", "345", "", "678", "East"],
            ["Auth", "A", "ori", "B", "zation", "C"],
        ] {
            result["cells"] = json!(
                positions
                    .iter()
                    .zip(values)
                    .map(|(address, value)| {
                        let kind = if value.is_empty() { "blank" } else { "text" };
                        json!({"address":address, "kind":kind,"value":value})
                    })
                    .collect::<Vec<_>>()
            );
            assert!(!check(result.clone()));
        }
        for (kind, value) in [("number", "123"), ("boolean", "true"), ("text", "Plan")] {
            result["cells"] = json!(
                positions
                    .iter()
                    .map(|address| json!({"address":address,"kind":kind,"value":value}))
                    .collect::<Vec<_>>()
            );
            assert!(check(result.clone()));
        }
        result["cells"][0] = json!({"address":"Z1","kind":"text","value":"a pi"});
        result["cells"][1] = json!({"address":"AA1","kind":"number","value":"42"});
        result["cells"][2] = json!({"address":"Z2","kind":"boolean","value":"false"});
        result["cells"][3] = json!({"address":"AA2","kind":"text","value":"k e y"});
        assert!(!check(result));
    }
}
