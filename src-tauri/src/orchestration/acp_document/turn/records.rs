//! Read a flat array of public measurements without normalizing the text.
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

#[cfg(test)]
mod tests {
    use super::*;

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
