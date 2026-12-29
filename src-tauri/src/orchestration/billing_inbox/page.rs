//! One signed manifest followed by up to sixteen unmodified invoice
//! envelopes. A page is one approval, one accounting group and one commit.
use super::*;
use crate::orchestration::billing_receipts::Statement;
use std::path::Path;
use trust::{Identity, Signed};
use zeroize::Zeroizing;

const MAX_BYTES: usize = MAX_INPUT + trust::MAX_ENVELOPE + 2 * (MAX_ROWS + 1);
pub(super) const START: &str = "0000000000000000000000000000000000000000000000000000000000000000";
pub(super) const LIMIT: u64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Header {
    pub identity: Identity,
    profile_generation: String,
    pub sequence: u64,
    previous_sha256: String,
    pub issued_at_ms: i64,
    statements_sha256: Vec<String>,
}

impl Signed for Header {
    const DOMAIN: &'static [u8] = trust::PAGE_DOMAIN;
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

pub(super) fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn hex_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Header {
    pub(super) fn verify(raw: &str, source: &Source, now: i64) -> Result<Self> {
        let header: Self = trust::authenticate(raw)?;
        if !source.matches(&header.identity)
            || header.profile_generation != source.generation
            || !(1..=LIMIT).contains(&header.sequence)
            || !hex_digest(&header.previous_sha256)
            || (header.sequence == 1) != (header.previous_sha256 == START)
            || !(1..=now).contains(&header.issued_at_ms)
            || !(1..=MAX_ROWS).contains(&header.statements_sha256.len())
            || !header.statements_sha256.iter().all(|s| hex_digest(s))
        {
            return Err(invalid());
        }
        Ok(header)
    }
}

pub(super) struct Page {
    pub header: Header,
    pub raw: Zeroizing<String>,
    pub statements: Zeroizing<Vec<String>>,
}

impl Page {
    pub(super) fn decode(bytes: &[u8], source: &Source, now: i64) -> Result<Self> {
        if bytes.len() > MAX_BYTES || !bytes.ends_with(b"\n") {
            return Err(invalid());
        }
        let mut lines = std::str::from_utf8(bytes).map_err(|_| invalid())?.lines();
        let raw = lines
            .next()
            .filter(|s| !s.contains('\r'))
            .ok_or_else(invalid)?;
        let header = Header::verify(raw, source, now)?;
        if header.sequence != source.sequence.checked_add(1).ok_or_else(invalid)?
            || header.previous_sha256 != source.head
            || header.issued_at_ms < source.issued
        {
            return Err(stale());
        }
        let mut statements = Zeroizing::new(Vec::new());
        let mut total = 0;
        for (index, expected) in header.statements_sha256.iter().enumerate() {
            let line = lines.next().ok_or_else(invalid)?;
            total += line.len();
            if total > MAX_INPUT || line.contains('\r') || digest(line) != *expected {
                return Err(invalid());
            }
            let bill: Statement = trust::authenticate(line)?;
            if bill.issued_at_ms > header.issued_at_ms
                || (index == 0 && bill.identity != header.identity)
                || !source.matches(&bill.identity)
                || bill.profile_generation != source.generation
            {
                return Err(invalid());
            }
            statements.push(line.to_owned());
        }
        if lines.next().is_some() {
            return Err(invalid());
        }
        Ok(Self {
            header,
            raw: Zeroizing::new(raw.into()),
            statements,
        })
    }

    pub(super) fn read(profile: &Path, source: &Source, now: i64) -> Result<Option<Self>> {
        let sequence = source
            .sequence
            .checked_add(1)
            .filter(|n| *n <= LIMIT)
            .ok_or_else(invalid)?;
        let directory = profile.join("billing-inbox");
        let path = directory.join(format!(
            "{}-{}-{sequence:016}.jsonl",
            source.provider, source.alias
        ));
        if !directory.try_exists().map_err(|_| invalid())? {
            return Ok(None);
        }
        let guard = crate::orchestration::store::snapshot::Directory::open(&directory)
            .map_err(|_| invalid())?;
        if !guard.member(&path).map_err(|_| invalid())? {
            return Ok(None);
        }
        #[cfg(unix)]
        let bytes = {
            use crate::orchestration::{
                lease_renewal::source::read_private, provider_private::private_directory,
            };
            private_directory(&directory)?;
            Zeroizing::new(read_private(&path, MAX_BYTES).map_err(|_| invalid())?)
        };
        #[cfg(windows)]
        let bytes = Zeroizing::new(
            taomni_profile_locks::windows_private_files::read_private(&path, MAX_BYTES)
                .map_err(|_| invalid())?,
        );
        #[cfg(not(any(unix, windows)))]
        let bytes: Zeroizing<Vec<u8>> = return Err(invalid());
        guard.verify().map_err(|_| invalid())?;
        Self::decode(&bytes, source, now).map(Some)
    }

    pub(super) fn next(&self, source: &Source) -> Source {
        Source {
            sequence: self.header.sequence,
            head: digest(&self.raw),
            issued: self.header.issued_at_ms,
            ..source.clone()
        }
    }
}
