//! Immutable, numbered public excerpts for a later question on a workspace
//! transport. Never overwrite the initial preopened resource or send paths.
use super::{
    Deserialize, Kind, Known, OrchestrationService, Permit, Preview, Record, Result, Sha256,
    Source, Value, Zeroizing, denied, json, stale,
};
use serde::{Deserializer, Serialize, de};
use sha2::Digest;
use std::{collections::BTreeSet, fmt, path::PathBuf};

const MAX_FILES: usize = 8;
const MAX_TOTAL: usize = 16 * 1024;

pub(super) fn count<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let n = usize::deserialize(d)?;
    if (2..=MAX_FILES).contains(&n) {
        Ok(Some(n))
    } else {
        Err(de::Error::custom("invalid workspace length"))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    ordinal: usize,
    bytes: usize,
    digest: String,
    confirmed: bool,
}

pub(in crate::orchestration) struct Approvals(Vec<Approval>);

impl<'de> Deserialize<'de> for Approvals {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Entries;
        impl<'de> de::Visitor<'de> for Entries {
            type Value = Approvals;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("individual workspace approvals in their original order")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Approvals, A::Error> {
                let mut entries = Vec::new();
                while let Some(row) = seq.next_element::<Approval>()? {
                    if entries.len() >= MAX_FILES
                        || row.ordinal != entries.len() + 1
                        || row.bytes == 0
                        || row.bytes > super::LIMIT
                        || row.digest.len() != 64
                        || !row.confirmed
                    {
                        return Err(de::Error::custom("invalid workspace approval"));
                    }
                    entries.push(row);
                }
                if entries.len() < 2 {
                    return Err(de::Error::invalid_length(entries.len(), &self));
                }
                Ok(Approvals(entries))
            }
        }
        d.deserialize_seq(Entries)
    }
}

pub(in crate::orchestration) enum ApprovalSet<'a> {
    Single(&'a str),
    Workspace(&'a Approvals),
}

#[derive(Clone)]
pub(super) struct Part {
    pub source: Source,
    pub bytes: usize,
}

impl Permit {
    pub(in crate::orchestration) fn capture_workspace(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Prose)
    }

    pub(in crate::orchestration) fn capture_sources(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Sources)
    }

    pub(in crate::orchestration) fn capture_jsonl(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Jsonl)
    }

    pub(in crate::orchestration) fn capture_ndjson(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Ndjson)
    }

    pub(in crate::orchestration) fn capture_tsv(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Tsv)
    }

    pub(in crate::orchestration) fn capture_tables(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Tables)
    }

    pub(in crate::orchestration) fn capture_quoted_tables(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::QuotedTables)
    }

    pub(in crate::orchestration) fn capture_columns(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Columns)
    }

    pub(in crate::orchestration) fn capture_objects(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Objects)
    }

    pub(in crate::orchestration) fn capture_records(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
    ) -> Result<Preview> {
        self.capture_group(owner, paths, Kind::Records)
    }

    fn capture_group(
        &self,
        owner: &OrchestrationService,
        paths: &[PathBuf],
        kind: Kind,
    ) -> Result<Preview> {
        if !self.workspace || !(2..=MAX_FILES).contains(&paths.len()) {
            return Err(denied());
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut parts = Vec::new();
        let mut texts = Vec::new();
        let mut bytes = 0usize;
        for path in paths {
            let (file, text) = self.select(owner, path, kind.extensions())?;
            if !kind.valid_content(&text) {
                return Err(denied());
            }
            bytes = bytes.checked_add(text.len()).ok_or_else(denied)?;
            if bytes > MAX_TOTAL
                || !ids.insert(file.identity.clone())
                || !names.insert(file.relative.to_lowercase())
            {
                return Err(denied());
            }
            parts.push(Part {
                source: file,
                bytes: text.len(),
            });
            texts.push(text);
        }
        // Check the escaped payload as well as the plain sizes before
        // offering it. Headers, session and question need separate room.
        workspace_block(&texts)?;
        Ok(self.preview(parts, texts, bytes, kind))
    }
}

impl Record {
    pub(super) fn authorized(&self, selection: &ApprovalSet<'_>) -> bool {
        match selection {
            ApprovalSet::Single(digest) => matches!(self.parts.as_slice(), [one]
                if self.known.files.is_none() && one.source.digest == *digest),
            ApprovalSet::Workspace(approvals) => {
                self.scope.workspace
                    && self.known.files == Some(self.parts.len())
                    && self.parts.len() == approvals.0.len()
                    && self.parts.iter().zip(&approvals.0).all(|(item, approval)| {
                        item.source.digest == approval.digest && item.bytes == approval.bytes
                    })
            }
        }
    }

    pub(super) fn binding(&self) -> [u8; 32] {
        let stamp = if let [item] = self.parts.as_slice() {
            json!([
                "taomni.acp.added-public-text.v2",
                self.known,
                item.source.digest,
                item.source.evidence(),
                self.scope.lease,
                self.scope.prior
            ])
        } else {
            let parts = self
                .parts
                .iter()
                .map(|item| json!([item.source.digest, item.source.evidence(), item.bytes]))
                .collect::<Vec<_>>();
            json!([
                "taomni.acp.added-public-workspace.v2",
                self.known,
                parts,
                self.scope.lease,
                self.scope.prior
            ])
        };
        Sha256::digest(stamp.to_string().as_bytes()).into()
    }

    pub(super) fn read(&self, owner: &OrchestrationService) -> Result<Vec<Zeroizing<String>>> {
        let profile = owner.data_dir().ok_or_else(denied)?;
        let mut texts = Vec::new();
        let mut bytes = 0usize;
        let kind = self.known.kind()?;
        for part in &self.parts {
            if !self.scope.valid(owner) {
                return Err(stale());
            }
            let text = part.source.read_types(
                self.scope.root(),
                profile,
                self.scope.vault,
                super::LIMIT,
                kind.extensions(),
            )?;
            if text.len() != part.bytes || !kind.valid_content(&text) {
                return Err(stale());
            }
            bytes = bytes.checked_add(text.len()).ok_or_else(stale)?;
            texts.push(text);
        }
        if bytes != self.known.bytes || !self.scope.valid(owner) {
            return Err(stale());
        }
        Ok(texts)
    }

    pub(super) fn disclose(&self, v: &mut Value, texts: &[Zeroizing<String>]) {
        if let ([one], [text]) = (self.parts.as_slice(), texts) {
            v["digest"] = json!(one.source.digest);
            v["relative"] = json!(one.source.relative);
            v["text"] = json!(text.as_str());
        } else {
            v["status"] = json!(if self.known.has_ndjson() {
                "turnNdjsonReady"
            } else if self.known.has_jsonl() {
                "turnJsonlReady"
            } else if self.known.has_tsv() {
                "turnTsvReady"
            } else if self.known.has_columns() {
                "turnColumnsReady"
            } else if self.known.has_objects() {
                "turnObjectsReady"
            } else if self.known.has_records() {
                "turnRecordsReady"
            } else if self.known.has_quoted_tables() {
                "turnQuotedTablesReady"
            } else if self.known.has_tables() {
                "turnTablesReady"
            } else if self.known.has_sources() {
                "turnSourcesReady"
            } else {
                "turnWorkspaceReady"
            });
            v["entries"] = Value::Array(self.parts.iter().zip(texts).enumerate().map(|(i,(part,text))| {
                json!({"ordinal":i+1,"relative":part.source.relative,"digest":part.source.digest,
                    "bytes":part.bytes,"text":text.as_str()})
            }).collect());
        }
    }
}

#[derive(Serialize)]
struct Block<'a> {
    #[serde(rename = "untrustedPublicWorkspace")]
    entries: Vec<Entry<'a>>,
}

#[derive(Serialize)]
struct Entry<'a> {
    ordinal: usize,
    text: &'a str,
}

fn workspace_block(texts: &[Zeroizing<String>]) -> Result<Zeroizing<String>> {
    let entries = texts
        .iter()
        .enumerate()
        .map(|(i, text)| Entry {
            ordinal: i + 1,
            text: text.as_str(),
        })
        .collect();
    let body = Zeroizing::new(serde_json::to_string(&Block { entries }).map_err(|_| denied())?);
    let escaped = Zeroizing::new(serde_json::to_string(body.as_str()).map_err(|_| denied())?);
    if escaped.len() > 24 * 1024 {
        return Err(denied());
    }
    Ok(body)
}

impl Known {
    pub(super) fn block(&self, texts: &[Zeroizing<String>]) -> Result<Zeroizing<String>> {
        match (self.files, texts) {
            (None, [one]) => Ok(Zeroizing::new(
                json!({"untrustedPublicText":one.as_str()}).to_string(),
            )),
            (Some(n), parts) if (2..=MAX_FILES).contains(&n) && parts.len() == n => {
                workspace_block(parts)
            }
            _ => Err(stale()),
        }
    }
}
