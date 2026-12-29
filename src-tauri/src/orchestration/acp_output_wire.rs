//! A duplicate update kind, session, message, block or text field can
//! otherwise be lost before the ordinary Value-based v2 decoder sees it.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::collections::HashSet;

struct Unambiguous;

impl<'de> Deserialize<'de> for Unambiguous {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(Self)
    }
}

impl<'de> Visitor<'de> for Unambiguous {
    type Value = Self;
    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("an unambiguous JSON frame")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut fields: A) -> Result<Self, A::Error> {
        while fields.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Self, A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = fields.next_key::<String>()? {
            if seen.len() >= 1024 || !seen.insert(key) {
                return Err(de::Error::custom("ambiguous frame"));
            }
            fields.next_value::<Self>()?;
        }
        Ok(self)
    }
}

pub(super) fn unique(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Unambiguous>(bytes).is_ok()
}

#[test]
fn r611_offline_text_refuses_duplicate_keys_even_inside_escaped_or_nested_content() {
    assert!(unique(br#"{"a":"b","c":[{}, 4.5, -3, true,null]}"#));
    for raw in [
        r#"{"method":"session/update","method":"other"}"#,
        r#"{"params":{"sessionId":"a","session\u0049d":"b"}}"#,
        r#"{"content":[{"text":"first","type":"text","text":"second"}]}"#,
        r#"{"a":1} {"a":2}"#,
    ] {
        assert!(!unique(raw.as_bytes()));
    }
}
