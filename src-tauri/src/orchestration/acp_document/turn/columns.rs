//! A column-oriented JSON export is one object of parallel scalar arrays.
//! Validate the borrowed keys and the literal value of every cell. The
//! transfer retains the exact bytes, including -0 and trailing zeros.
use super::table;
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{collections::BTreeSet, fmt};

struct Columns;

impl<'de> Deserialize<'de> for Columns {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Export;

        impl<'de> Visitor<'de> for Export {
            type Value = Columns;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a public measurement with equally sized columns")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Columns, M::Error> {
                let mut names = BTreeSet::new();
                let mut rows = None;
                while let Some(name) = map.next_key::<&'de str>()? {
                    if names.len() == 16 || !table::header(name) || !names.insert(name) {
                        return Err(M::Error::custom("invalid or duplicate measurement column"));
                    }
                    let cells = map.next_value::<Vec<&'de RawValue>>()?;
                    if !(1..=128).contains(&cells.len())
                        || rows.is_some_and(|count| count != cells.len())
                    {
                        return Err(M::Error::custom("invalid measurement count"));
                    }
                    rows = Some(cells.len());
                    let flags = matches!(cells[0].get(), "true" | "false");
                    let consistent = cells.iter().all(|cell| {
                        if flags {
                            matches!(cell.get(), "true" | "false")
                        } else {
                            table::decimal(cell.get())
                        }
                    });
                    if !consistent {
                        return Err(M::Error::custom("invalid measurement column value"));
                    }
                }
                if names.len() < 2 {
                    return Err(M::Error::custom("incomplete measurement"));
                }
                Ok(Columns)
            }
        }

        decoder.deserialize_map(Export)
    }
}

pub(super) fn valid(text: &str) -> bool {
    text.len() <= super::LIMIT
        && text.is_ascii()
        && text.split('\r').skip(1).all(|rest| rest.starts_with('\n'))
        && serde_json::from_str::<Columns>(text).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAIR: &str =
        "{\r\n\t\"sample\":[1,2], \"ratio\":[-0.4000,-0],\r\n\"ok\":[true,false]}\r\n";

    #[test]
    fn r2566_column_export_accepts_independent_types_and_preserves_the_original_grammar() {
        assert!(valid(PAIR));
        assert!(valid(r#"{"x":[-999999999.999999],"c16":[true]}"#));
        assert!(valid(&format!("{PAIR: <4096}")));
        assert!(!valid(&format!("{PAIR: <4097}")));
        let columns = (1..=16)
            .map(|n| format!(r#""c{n}":[0]"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(valid(&format!("{{{columns}}}")));
        assert!(!valid(&format!("{{{columns},\"ok\":[true]}}")));
        let export = |n| {
            let cells = vec!["0"; n].join(",");
            format!(r#"{{"sample":[{cells}],"value":[{cells}]}}"#)
        };
        assert!(valid(&export(128)));
        assert!(!valid(&export(129)));
    }

    #[test]
    fn r2566_column_export_rejects_ragged_mixed_or_ambiguous_measurements() {
        for text in [
            "",
            "{}",
            r#"{"x":[1]}"#,
            r#"{"x":[],"y":[]}"#,
            r#"{"x":[1],"y":[2,3]}"#,
            r#"{"x":[true,2],"y":[1,2]}"#,
            r#"{"x":[1,false],"y":[1,2]}"#,
            r#"{"x":[1],"y":[2],"x":[3]}"#,
            r#"{"x":[1],"\u0079":[2]}"#,
            r#"{"x":[1],"c17":[2]}"#,
            r#"{"x":[1],"y":[2],"note":["a"]}"#,
            r#"{"x":1,"y":2}"#,
            r#"[{"x":1,"y":2}]"#,
            r#"{"x":[1],"y":[2]} {}"#,
            r#"{"x":[1],"y":[2,]}"#,
            r#"{"x":[1],"y":[2],}"#,
        ] {
            assert!(!valid(text), "{text}");
        }
        for value in [
            r#""1""#,
            "{}",
            "null",
            "[]",
            "[1]",
            "01",
            "-01",
            "+1",
            "1e1",
            "NaN",
            "1000000000",
            "1.0000001",
            "１",
        ] {
            assert!(!valid(&format!(r#"{{"x":[1],"y":[{value}]}}"#)));
        }
        assert!(!valid(&format!("{PAIR}\r")));
    }
}
