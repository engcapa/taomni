//! The original picker and its exact marker determine the only eligible format.
use super::{
    JSONL_TYPES, Known, NDJSON_TYPES, PROSE_TYPES, RECORD_TYPES, Result, SOURCE_TYPES, TABLE_TYPES,
    TSV_TYPES, denied, records, table,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Prose,
    Sources,
    Tsv,
    Jsonl,
    Ndjson,
    Tables,
    Records,
}

impl Kind {
    pub(super) fn valid_content(self, text: &str) -> bool {
        match self {
            Self::Records => records::valid(text),
            Self::Tsv => table::valid_tsv(text),
            Self::Jsonl => records::valid_lines(text),
            Self::Ndjson => records::valid_ndjson(text),
            Self::Tables => table::valid(text),
            Self::Sources | Self::Prose => true,
        }
    }

    pub(super) fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Prose => PROSE_TYPES,
            Self::Sources => SOURCE_TYPES,
            Self::Tsv => TSV_TYPES,
            Self::Jsonl => JSONL_TYPES,
            Self::Ndjson => NDJSON_TYPES,
            Self::Tables => TABLE_TYPES,
            Self::Records => RECORD_TYPES,
        }
    }
}

impl Known {
    pub(super) fn kind(&self) -> Result<Kind> {
        let mut marked = [
            (self.has_sources(), Kind::Sources),
            (self.has_tables(), Kind::Tables),
            (self.has_records(), Kind::Records),
            (self.has_tsv(), Kind::Tsv),
            (self.has_jsonl(), Kind::Jsonl),
            (self.has_ndjson(), Kind::Ndjson),
        ]
        .into_iter()
        .filter_map(|(present, kind)| present.then_some(kind));
        let Some(kind) = marked.next() else {
            return Ok(Kind::Prose);
        };
        if marked.next().is_some() {
            return Err(denied());
        }
        self.files.map(|_| kind).ok_or_else(denied)
    }
}
