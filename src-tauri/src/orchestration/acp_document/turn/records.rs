//! Read public measurements without normalizing the selected text.
//! A map collected by serde_json::Value would drop duplicate field names.
//! Borrow each token so that escaped names and rounded numbers cannot hide
//! differences between what the owner reviews and what the session sees.
use super::table;
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt};

#[derive(PartialEq, Eq)]
enum Field {
    Decimal,
    Boolean,
}

#[derive(PartialEq, Eq)]
struct Shape<'a>(BTreeMap<&'a str, Field>);

impl<'de> Deserialize<'de> for Shape<'de> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Row;

        impl<'de> Visitor<'de> for Row {
            type Value = Shape<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a public measurement record")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = BTreeMap::new();
                while let Some(name) = map.next_key::<&'de str>()? {
                    if fields.len() == 16 || !table::header(name) || fields.contains_key(name) {
                        return Err(M::Error::custom("invalid or duplicate field"));
                    }
                    let value: &'de RawValue = map.next_value()?;
                    let kind = match value.get() {
                        "true" | "false" => Field::Boolean,
                        raw if table::decimal(raw) => Field::Decimal,
                        _ => return Err(M::Error::custom("invalid measurement")),
                    };
                    fields.insert(name, kind);
                }
                if fields.len() < 2 {
                    return Err(M::Error::custom("incomplete measurement"));
                }
                Ok(Shape(fields))
            }
        }

        decoder.deserialize_map(Row)
    }
}

pub(super) fn valid(text: &str) -> bool {
    if text.len() > super::LIMIT || !text.is_ascii() {
        return false;
    }
    let Ok(rows) = serde_json::from_str::<Vec<Shape<'_>>>(text) else {
        return false;
    };
    (1..=128).contains(&rows.len()) && rows.windows(2).all(|pair| pair[0] == pair[1])
}

/// One standalone .json measurement may span lines. Do not wrap it in
/// an array or reinterpret line-oriented data as a single record.
pub(super) fn valid_object(text: &str) -> bool {
    text.len() <= super::LIMIT
        && text.is_ascii()
        && text.split('\r').skip(1).all(|rest| rest.starts_with('\n'))
        && serde_json::from_str::<Shape<'_>>(text).is_ok()
}

/// Each physical line must be exactly one object. Reuse the borrowing
/// visitor, including its duplicate-field and raw-number checks. Never
/// join lines into a JSON array or parse and reserialize the public text.
pub(super) fn valid_lines(text: &str) -> bool {
    if text.is_empty() || text.len() > super::LIMIT || !text.is_ascii() {
        return false;
    }
    let separator = if text.contains('\r') { "\r\n" } else { "\n" };
    let body = text.strip_suffix(separator).unwrap_or(text);
    let mut first = None;
    for (index, line) in body.split(separator).enumerate() {
        if index == 128 || line.contains(['\r', '\n']) {
            return false;
        }
        let Ok(row) = serde_json::from_str::<Shape<'_>>(line) else {
            return false;
        };
        if let Some(known) = &first {
            if known != &row {
                return false;
            }
        } else {
            first = Some(row);
        }
    }
    first.is_some()
}

pub(super) fn valid_ndjson(text: &str) -> bool {
    text.ends_with('\n') && valid_lines(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2431_json_object_preserves_a_single_measurement_across_physical_lines() {
        let row = "{\r\n  \"ratio\": -0.4000,\r\n  \"ok\": true\r\n}\r\n";
        assert!(valid_object(row));
        assert!(!valid(row) && !valid_lines(row) && !valid_ndjson(row));
        assert!(valid_object(
            " \t{\n\"c16\":-0, \"count\":999999999.000001 } "
        ));
        assert!(valid_object(&format!("{row: <4096}")));
        assert!(!valid_object(&format!("{row: <4097}")));
        let fields = (1..=16)
            .map(|i| format!(r#""c{i}":true"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(valid_object(&format!("{{{fields}}}")));
        assert!(!valid_object(&format!("{{{fields},\"ok\":false}}")));
    }

    #[test]
    fn r2431_json_object_rejects_arrays_extra_records_and_ambiguous_fields() {
        let row = r#"{"sample":1,"valid":true}"#;
        assert!(valid(&format!("[{row}]")));
        assert!(!valid_object(&format!("[{row}]")));
        assert!(!valid_object(&format!("{row}\n{row}\n")));
        assert!(!valid_object(&format!("{row}\r")));
        for invalid in [
            "",
            "{}",
            r#"{"sample":1}"#,
            r#"{"sample":1,"valid":true,"sample":2}"#,
            r#"{"sample":1,"\u0078":1}"#,
            r#"{"sample":1,"name":"abc"}"#,
            r#"{"x":1,"token":false}"#,
            r#"{"x":1,"y":[1]}"#,
            r#"{"x":1,"y":{"z":2}}"#,
            r#"{"x":1,"y":1e2}"#,
            r#"{"x":1,"y":"2"}"#,
            r#"{"x":1,"y":null}"#,
            r#"{"x":1,"y":1.0000001}"#,
            r#"{"x":1000000000,"y":true}"#,
        ] {
            assert!(!valid_object(invalid), "{invalid}");
        }
    }

    #[test]
    fn r1971_ndjson_requires_every_record_to_terminate_with_the_same_newline() {
        let row = r#"{"x":-0.000,"valid":true}"#;
        let second = r#"{"valid":false,"x":2.0001}"#;
        for newline in ["\n", "\r\n"] {
            let pair = format!("{row}{newline}\t{second} ");
            assert!(valid_lines(&pair));
            assert!(!valid_ndjson(&pair));
            assert!(valid_ndjson(&format!("{pair}{newline}")));
            assert!(!valid_ndjson(&format!("{pair}{newline}{newline}")));
            assert!(!valid_ndjson(&format!("{newline}{pair}{newline}")));
        }
        assert!(valid_ndjson(&format!("{row: <4095}\n")));
        assert!(!valid_ndjson(&format!("{row: <4096}\n")));
        assert!(valid_ndjson(&format!("{row}\n").repeat(128)));
        assert!(!valid_ndjson(&format!("{row}\n").repeat(129)));
        assert!(!valid_ndjson(&format!("{row}\n{second}\r\n")));
        assert!(!valid_ndjson(&format!("{row}\r\n{second}\n")));
        for bad in [
            r#"{"x":1,"valid":0}"#,
            r#"{"x":1e2,"valid":false}"#,
            r#"{"x":1,"x":1,"valid":true}"#,
            r#"{"x":1,"secret":false}"#,
        ] {
            assert!(!valid_ndjson(&format!("{row}\n{bad}\n")));
        }
    }

    #[test]
    fn r1821_json_lines_accept_only_complete_rows_with_the_same_public_measurement_types() {
        let row = r#"{"x":-0.000,"valid":true}"#;
        let second = r#"{"valid":false, "x":0}"#;
        for newline in ["\n", "\r\n"] {
            let pair = format!("{row}{newline}\t{second} ");
            assert!(valid_lines(&pair));
            assert!(valid_lines(&format!("{pair}{newline}")));
            assert!(!valid_lines(&format!("{pair}{newline}{newline}")));
            assert!(!valid_lines(&format!("{newline}{pair}")));
        }
        assert!(valid_lines(&format!("{row}\n").repeat(128)));
        assert!(!valid_lines(&format!("{row}\n").repeat(129)));
        assert!(valid_lines(&format!("{row: <4096}")));
        assert!(!valid_lines(&format!("{row: <4097}")));
        for bad in [
            "",
            " ",
            "[]",
            r#"{"x":1,"x":1,"valid":true}"#,
            r#"{"\u0078":1,"valid":false}"#,
            r#"{"x":1e1,"valid":true}"#,
            r#"{"x":"1","valid":true}"#,
            r#"{"x":1,"valid":0}"#,
            r#"{"x":0,"y":true}"#,
            r#"{"x":null,"valid":true}"#,
            r#"{"user":4,"valid":true}"#,
            r#"{"x":0,"valid":[]}"#,
            r#"{"x":0,"valid":true},{"x":1,"valid":false}"#,
            "{\n\"x\":1,\"valid\":true}",
            "{\r\"x\":1,\"valid\":true}",
        ] {
            assert!(!valid_lines(&format!("{row}\n{bad}\n")), "{bad}");
        }
        assert!(!valid_lines(&format!("{row}\n{row}\r\n")));
        assert!(!valid_lines(&format!("{row}\r\n{row}\n")));
        assert!(!valid(&format!("{row}\n{row}")));
    }

    #[test]
    fn r1416_record_names_bind_types_independently_of_key_order() {
        assert!(valid(
            "[\r\n  {\"x\": -0.000001,\"valid\":true},\n {\"valid\": false, \"x\": 2} ]"
        ));
        assert!(valid(r#"[{"c1":999999999.999999,"c16":-999999999}]"#));
        for sample in [
            r#"[{"x":1,"y":2},{"x":2,"z":2}]"#,
            r#"[{"x":1,"y":2},{"y":false,"x":2}]"#,
            r#"[{"x":1,"y":2},{"x":2,"y":1,"ok":true}]"#,
            r#"[{"x":1,"y":2},{"x":1}]"#,
        ] {
            assert!(!valid(sample));
        }
    }

    #[test]
    fn r1416_records_reject_duplicate_escaped_unknown_or_nested_fields() {
        for sample in [
            r#"[{"x":1,"y":2,"x":1}]"#,
            r#"[{"x":1,"\u0079":2}]"#,
            r#"[{"x":1,"password":1}]"#,
            r#"[{"x":1,"c17":true}]"#,
            r#"[{"x":1,"ok":{"x":1,"ok":true}}]"#,
            r#"[{"x":1,"y":[1,2]}]"#,
            r#"[{"x":1,"y":"text"}]"#,
            r#"[{"x":1,"y":null}]"#,
            r#"[{"x":1,"y":true},]"#,
            r#"[{"x":1,"y":true}] {}"#,
            r#"{"x":1,"y":true}"#,
            "[]",
            "[{}]",
        ] {
            assert!(!valid(sample));
        }
    }

    #[test]
    fn r1416_json_decimal_spelling_and_document_limits_are_checked_before_delivery() {
        for value in [
            "+1",
            ".1",
            "00",
            "-01",
            "1.",
            "2e2",
            "1e-7",
            "1000000000",
            "0.0000001",
        ] {
            assert!(!valid(&format!(r#"[{{"x":{value},"y":1}}]"#)));
        }
        let list = |n| format!("[{}]", vec![r#"{"x":1,"y":2}"#; n].join(","));
        assert!(valid(&list(128)));
        assert!(!valid(&list(129)));
        let fields = (1..=16)
            .map(|i| format!(r#""c{i}":false"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(valid(&format!("[{{{fields}}}]")));
        assert!(!valid(&format!("[{{{fields},\"ok\":true}}]")));
        let full = format!("{:4096}", list(1));
        assert!(valid(&full));
        assert!(!valid(&(full + " ")));
    }
}
