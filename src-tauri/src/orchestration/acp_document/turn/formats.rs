//! The original picker and its exact marker determine the only eligible format.
use super::{
    Known, PROSE_TYPES, RECORD_TYPES, Result, SOURCE_TYPES, TABLE_TYPES, TSV_TYPES, denied,
    records, table,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Prose,
    Sources,
    Tsv,
    Tables,
    Records,
}

impl Kind {
    pub(super) fn valid_content(self, text: &str) -> bool {
        match self {
            Self::Records => records::valid(text),
            Self::Tsv => table::valid_tsv(text),
            Self::Tables => table::valid(text),
            Self::Sources | Self::Prose => true,
        }
    }

    pub(super) fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Prose => PROSE_TYPES,
            Self::Sources => SOURCE_TYPES,
            Self::Tsv => TSV_TYPES,
            Self::Tables => TABLE_TYPES,
            Self::Records => RECORD_TYPES,
        }
    }
}

impl Known {
    pub(super) fn kind(&self) -> Result<Kind> {
        let kind = match (
            self.has_sources(),
            self.has_tables(),
            self.has_records(),
            self.has_tsv(),
        ) {
            (false, false, false, false) => return Ok(Kind::Prose),
            (true, false, false, false) => Kind::Sources,
            (false, true, false, false) => Kind::Tables,
            (false, false, true, false) => Kind::Records,
            (false, false, false, true) => Kind::Tsv,
            _ => return Err(denied()),
        };
        self.files.map(|_| kind).ok_or_else(denied)
    }
}
