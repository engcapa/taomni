//! Check for duplicate fields before converting untrusted LSP and DAP replies to
//! serde_json::Value. Escaped field names are compared after decoding.
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, SeqAccess, Visitor},
};
use std::{collections::BTreeSet, fmt};

pub(in super::super) fn valid(frame: &[u8]) -> bool {
    serde_json::from_slice::<Node>(frame).is_ok()
}

struct Node;
impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Self)
    }
}
impl<'de> Visitor<'de> for Node {
    type Value = Self;
    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("JSON with unique object names")
    }
    fn visit_bool<E: Error>(self, _: bool) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_unit<E: Error>(self) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_u64<E: Error>(self, _: u64) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_i64<E: Error>(self, _: i64) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_f64<E: Error>(self, _: f64) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_str<E: Error>(self, _: &str) -> Result<Self, E> {
        Ok(Self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut rows: A) -> Result<Self, A::Error> {
        while rows.next_element::<Node>()?.is_some() {}
        Ok(Self)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Self, A::Error> {
        let mut names = BTreeSet::new();
        while let Some(key) = fields.next_key::<String>()? {
            if !names.insert(key) {
                return Err(A::Error::custom("ambiguous field"));
            }
            fields.next_value::<Node>()?;
        }
        Ok(Self)
    }
}
