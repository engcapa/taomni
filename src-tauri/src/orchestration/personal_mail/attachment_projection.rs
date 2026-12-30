//! The signed host returns ordinary message headers, which may include
//! addresses, private filenames and snippets. No such field is serialized
//! into the owner view. Keep only opaque choices and a digest between steps.
use super::*;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::{collections::BTreeSet, io::Write};

const MAX_PAGE: usize = 1024 * 1024;
const MAX_PART: u64 = 64 * 1024 * 1024;

struct Frame {
    remaining: usize,
    hash: Sha256,
}
impl Write for Frame {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| std::io::Error::other("header limit"))?;
        self.hash.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// Apply a second, smaller cap after the host's existing transport limit.
// Hash the complete page without allocating another copy of the wire data.
pub(super) fn fingerprint(page: &Value) -> Result<[u8; 32]> {
    let mut frame = Frame {
        remaining: MAX_PAGE,
        hash: Sha256::new(),
    };
    serde_json::to_writer(&mut frame, page).map_err(|_| denied())?;
    Ok(frame.hash.finalize().into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Header {
    account_id: String,
    folder: String,
    uid: u32,
    message_id: Option<String>,
    subject: String,
    date_ts: Option<i64>,
    flags: Vec<String>,
    has_attachments: bool,
    attachment_count: usize,
    attachments: Vec<Part>,
    body_cached: bool,
    raw_size: Option<u32>,
    #[serde(rename = "from")]
    _from: Option<IgnoredAny>,
    #[serde(rename = "to")]
    _to: Option<IgnoredAny>,
    #[serde(rename = "cc")]
    _cc: Option<IgnoredAny>,
    #[serde(rename = "snippet")]
    _snippet: Option<IgnoredAny>,
    #[serde(rename = "inReplyTo")]
    _in_reply_to: Option<IgnoredAny>,
    #[serde(rename = "references")]
    _references: Option<IgnoredAny>,
    #[serde(rename = "listUnsubscribe")]
    _list: Option<IgnoredAny>,
    #[serde(rename = "receiptTo")]
    _receipt: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Part {
    name: Option<String>,
    content_type: Option<String>,
    size: Option<u64>,
    section: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Metadata {
    position: usize,
    kind: &'static str,
    bytes: u64,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Choice {
    pub(super) message_ref: String,
    position: usize,
    sent_at_ms: i64,
    attachment_count: usize,
}

impl Part {
    fn project(&self, epoch: u64, position: usize) -> Option<Metadata> {
        let filename = self.name.as_deref()?;
        let (stem, extension) = filename.split_once('.')?;
        let bytes = self.size?;
        if !label(stem, epoch)
            || filename.len() > 192
            || self.section.is_some()
            || !(1..=MAX_PART).contains(&bytes)
        {
            return None;
        }
        let mime = self.content_type.as_deref()?;
        if mime.len() > 96 || !mime.is_ascii() || !extension.is_ascii() {
            return None;
        }
        // Classify matching declared formats only. Do not infer a type
        // from a suffix alone or claim the actual content is safe.
        let kind = match (
            mime.to_ascii_lowercase().as_str(),
            extension.to_ascii_lowercase().as_str(),
        ) {
            ("application/pdf", "pdf") => "pdf",
            ("text/plain", "txt") => "text",
            ("image/png", "png") => "png",
            ("image/jpeg", "jpg" | "jpeg") => "jpeg",
            ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx") => {
                "docx"
            }
            ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx") => "xlsx",
            (
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                "pptx",
            ) => "pptx",
            _ => return None,
        };
        Some(Metadata {
            position,
            kind,
            bytes,
        })
    }
}

impl Header {
    fn metadata(&self, epoch: u64) -> Option<Vec<Metadata>> {
        let id = self.message_id.as_deref()?;
        let (left, right) = id.split_once('@')?;
        if left.is_empty()
            || right.is_empty()
            || right.contains('@')
            || id.len() > 512
            || !id
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>'))
            || !single_line(
                &self.subject,
                512,
                &EphemeralSecretFilter::new(epoch, vec![]),
            )
            || !self.body_cached
            || !self.has_attachments
            || !(1..=LIMIT).contains(&self.attachment_count)
            || self.attachments.len() != self.attachment_count
            || !matches!(self.date_ts, Some(1..=4_102_444_799))
            || self
                .flags
                .iter()
                .any(|v| v.eq_ignore_ascii_case("\\Draft") || v.eq_ignore_ascii_case("\\Deleted"))
        {
            return None;
        }
        let mut names = BTreeSet::new();
        let mut metadata = Vec::with_capacity(self.attachment_count);
        let mut total = 0u64;
        for (index, part) in self.attachments.iter().enumerate() {
            let row = part.project(epoch, index + 1)?;
            if !names.insert(part.name.as_deref()?.to_lowercase()) {
                return None;
            }
            total = total.checked_add(row.bytes)?;
            metadata.push(row);
        }
        if self.raw_size.is_some_and(|n| total > u64::from(n)) {
            return None;
        }
        Some(metadata)
    }
}

pub(super) struct Page {
    headers: Vec<Header>,
}
impl Page {
    pub(super) fn checked(account: &str, folder: &str, reply: Value) -> Result<Self> {
        if !reply.as_array().is_some_and(|rows| rows.len() <= 33) {
            return Err(denied());
        }
        let headers: Vec<Header> = serde_json::from_value(reply).map_err(|_| denied())?;
        let mut seen = BTreeSet::new();
        let mut prior = None;
        for h in &headers {
            let key = (h.date_ts.unwrap_or_default(), h.uid);
            if h.account_id != account
                || h.folder != folder
                || h.uid == 0
                || !seen.insert(h.uid)
                || prior.is_some_and(|last| last <= key)
            {
                return Err(denied());
            }
            prior = Some(key);
        }
        Ok(Self { headers })
    }

    fn eligible(&self, index: usize, epoch: u64) -> Option<Vec<Metadata>> {
        if index >= 32 {
            return None;
        }
        let header = self.headers.get(index)?;
        let id = header.message_id.as_ref()?;
        if self.headers.iter().enumerate().any(|(n, item)| {
            n != index
                && (item
                    .message_id
                    .as_ref()
                    .is_some_and(|other| other.eq_ignore_ascii_case(id))
                    || item.subject.eq_ignore_ascii_case(&header.subject))
        }) {
            return None;
        }
        header.metadata(epoch)
    }

    pub(super) fn candidates(&self, epoch: u64) -> (Vec<Choice>, bool) {
        let mut choices = Vec::new();
        let mut limited = self.headers.len() > 32;
        for (index, header) in self.headers.iter().take(32).enumerate() {
            if !header.has_attachments
                && header.attachment_count == 0
                && header.attachments.is_empty()
            {
                continue;
            }
            if choices.len() == LIMIT || self.eligible(index, epoch).is_none() {
                limited = true;
                continue;
            }
            choices.push(Choice {
                message_ref: Uuid::new_v4().to_string(),
                position: index + 1,
                sent_at_ms: header.date_ts.unwrap_or_default() * 1000,
                attachment_count: header.attachment_count,
            });
        }
        (choices, limited)
    }

    pub(super) fn selected(&self, choice: &Choice, epoch: u64) -> Result<Value> {
        let index = choice.position.checked_sub(1).ok_or_else(denied)?;
        let metadata = self.eligible(index, epoch).ok_or_else(denied)?;
        if metadata.len() != choice.attachment_count
            || self.headers[index].date_ts.unwrap_or_default() * 1000 != choice.sent_at_ms
        {
            return Err(denied());
        }
        Ok(json!({"choice":choice,"parts":metadata}))
    }
}
