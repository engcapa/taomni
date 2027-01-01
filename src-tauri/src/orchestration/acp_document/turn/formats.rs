//! The original picker and its exact marker determine the only eligible format.
use super::{
    JSONL_TYPES, Known, NDJSON_TYPES, PROSE_TYPES, RECORD_TYPES, Result, SOURCE_TYPES, TABLE_TYPES,
    TSV_TYPES, columns, denied, records, table,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Prose,
    Sources,
    Tsv,
    Jsonl,
    Ndjson,
    Tables,
    QuotedTables,
    Records,
    Objects,
    Columns,
}

impl Kind {
    pub(super) fn valid_content(self, text: &str) -> bool {
        match self {
            Self::Records => records::valid(text),
            Self::Objects => records::valid_object(text),
            Self::Columns => columns::valid(text),
            Self::Tsv => table::valid_tsv(text),
            Self::Jsonl => records::valid_lines(text),
            Self::Ndjson => records::valid_ndjson(text),
            Self::Tables => table::valid(text),
            Self::QuotedTables => table::valid_quoted(text),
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
            Self::Tables | Self::QuotedTables => TABLE_TYPES,
            Self::Records | Self::Objects | Self::Columns => RECORD_TYPES,
        }
    }
}

impl Known {
    pub(in crate::orchestration) fn has_sources(&self) -> bool {
        self.sources == Some(true)
    }

    pub(in crate::orchestration) fn has_tables(&self) -> bool {
        self.tables == Some(true)
    }

    pub(in crate::orchestration) fn has_columns(&self) -> bool {
        self.columns == Some(true)
    }

    pub(in crate::orchestration) fn has_objects(&self) -> bool {
        self.objects == Some(true)
    }

    pub(in crate::orchestration) fn has_records(&self) -> bool {
        self.records == Some(true)
    }

    pub(in crate::orchestration) fn has_jsonl(&self) -> bool {
        self.jsonl == Some(true)
    }

    pub(in crate::orchestration) fn has_ndjson(&self) -> bool {
        self.ndjson == Some(true)
    }

    pub(in crate::orchestration) fn has_tsv(&self) -> bool {
        self.tsv == Some(true)
    }

    pub(in crate::orchestration) fn has_quoted_tables(&self) -> bool {
        self.quoted_tables == Some(true)
    }

    pub(super) fn kind(&self) -> Result<Kind> {
        let mut marked = [
            (self.has_sources(), Kind::Sources),
            (self.has_tables(), Kind::Tables),
            (self.has_quoted_tables(), Kind::QuotedTables),
            (self.has_records(), Kind::Records),
            (self.has_columns(), Kind::Columns),
            (self.has_objects(), Kind::Objects),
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
