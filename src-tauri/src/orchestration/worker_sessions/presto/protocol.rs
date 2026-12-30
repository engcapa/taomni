//! Only PrestoDB 0.300's inline HTTP/1.1 statement protocol. The coordinator
//! supplies a cursor, never a destination. No opaque URI is passed to hyper.
use super::super::verified_http::MAX_BYTES;
use super::{Failure, Target, catalog::Query};
use Failure::Unconfirmed;
use hyper::{HeaderMap, StatusCode, Version};
use serde::{Deserialize, de::IgnoredAny};
use uuid::Uuid;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;
pub(super) const MAX_PAGES: usize = 20;
const START: &str = "x-presto-started-transaction-id";
const CLEAR: &str = "x-presto-clear-transaction-id";

pub(super) use super::super::hive_response::{Header, Queries};
pub(super) fn headers(
    status: StatusCode,
    version: Version,
    h: &HeaderMap,
    stop: bool,
) -> Result<Header> {
    super::super::hive_response::headers(status, version, h, stop, START, CLEAR)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Page {
    id: String,
    #[serde(rename = "infoUri")]
    _info: Option<IgnoredAny>,
    #[serde(rename = "partialCancelUri")]
    _partial: Option<IgnoredAny>,
    next_uri: Option<String>,
    columns: Option<Vec<Column>>,
    data: Option<Vec<Vec<Cell>>>,
    binary_data: Option<IgnoredAny>,
    stats: Stats,
    error: Option<IgnoredAny>,
    warnings: Vec<IgnoredAny>,
    update_type: Option<String>,
    update_count: Option<IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Cell {
    Text(String),
    Bool(bool),
}
#[derive(Deserialize)]
struct Stats {
    state: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Column {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    type_signature: Signature,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Signature {
    raw_type: String,
    arguments: Vec<Argument>,
    type_arguments: Vec<IgnoredAny>,
    literal_arguments: Vec<IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Argument {
    kind: String,
    value: u64,
}
impl Column {
    fn matches(&self, name: &str, kind: &str) -> bool {
        let signature = &self.type_signature;
        self.name == name
            && self.kind == kind
            && signature.raw_type == kind
            && signature.literal_arguments.is_empty()
            && signature.type_arguments.is_empty()
            && match kind {
                "boolean" => signature.arguments.is_empty(),
                "varchar" => {
                    matches!(signature.arguments.as_slice(),[arg] if arg.kind=="LONG_LITERAL" && arg.value==2147483647)
                }
                _ => false,
            }
    }
}

struct Cursor {
    executing: bool,
    token: usize,
    path: Zeroizing<String>,
}

fn advance(t: &Target, id: &str, old: Option<&Cursor>, next: &str) -> Result<Cursor> {
    let root = format!("https://{}:{}/v1/statement/", t.host, t.port);
    let (path, slug) = next
        .strip_prefix(&root)
        .and_then(|tail| tail.split_once("?slug=x"))
        .ok_or(Unconfirmed)?;
    if !super::digest(slug, 32)
        || slug.as_bytes()[12] != b'4'
        || !matches!(slug.as_bytes()[16], b'8' | b'9' | b'a' | b'b')
        || old.is_some_and(|c| c.path.split_once("?slug=x").map(|(_, v)| v) != Some(slug))
    {
        return Err(Unconfirmed);
    }
    let mut parts = path.split('/');
    let (phase, executing) = match parts.next() {
        Some("queued") => ("queued", false),
        Some("executing") => ("executing", true),
        _ => return Err(Unconfirmed),
    };
    // The queued handler can serve executing result zero directly. Its
    // first executing nextUri therefore carries token one, never zero.
    let token = match old {
        None if !executing => 1,
        Some(prev) if prev.executing == executing => prev.token + 1,
        Some(prev) if !prev.executing && executing => 1,
        _ => return Err(Unconfirmed),
    };
    if parts.next() != Some(id)
        || parts.next() != Some(token.to_string().as_str())
        || parts.next().is_some()
    {
        return Err(Unconfirmed);
    }
    Ok(Cursor {
        executing,
        token,
        path: Zeroizing::new(format!("/v1/statement/{phase}/{id}/{token}?slug=x{slug}")),
    })
}

#[derive(Default)]
pub(super) struct Pages {
    id: Option<String>,
    next: Option<Cursor>,
    started: Option<Uuid>,
    cleared: bool,
    described: bool,
    control: bool,
    query: Option<Query>,
    update: bool,
    count: usize,
    state: usize,
    rows: Vec<Vec<String>>,
    finished: bool,
    invalid: bool,
}
impl Pages {
    pub(super) fn path(&self) -> Option<&str> {
        if self.invalid {
            return None;
        }
        self.next.as_ref().map(|n| n.path.as_str())
    }
    pub(super) fn finish(self) -> Result<(Option<Uuid>, Vec<Vec<String>>)> {
        if self.invalid || !self.finished {
            return Err(Unconfirmed);
        }
        Ok((self.started, self.rows))
    }
    // On any malformed frame the chain is spent, including all previously
    // accepted rows and the capability to advance from the last valid URI.
    pub(super) fn push(
        &mut self,
        t: &Target,
        query: Query,
        seen: &mut Queries,
        header: Header,
        raw: &[u8],
    ) -> Result<bool> {
        if self.finished || self.invalid || self.count >= MAX_PAGES || raw.len() > MAX_BYTES {
            self.invalid = true;
            return Err(Unconfirmed);
        }
        self.invalid = true;
        self.count += 1;
        let page: Page = serde_json::from_slice(raw).map_err(|_| Unconfirmed)?;
        if self.query.is_some_and(|saved| saved != query)
            || page.binary_data.is_some()
            || page.error.is_some()
            || !page.warnings.is_empty()
            || page.update_count.is_some()
        {
            return Err(Unconfirmed);
        }
        self.query = Some(query);
        if let Some(id) = &self.id {
            if *id != page.id {
                return Err(Unconfirmed);
            }
        } else {
            seen.reserve(&page.id)?;
            self.id = Some(page.id.clone());
        }
        let stage = [
            "WAITING_FOR_PREREQUISITES",
            "QUEUED",
            "WAITING_FOR_RESOURCES",
            "DISPATCHING",
            "PLANNING",
            "STARTING",
            "RUNNING",
            "FINISHING",
            "FINISHED",
        ]
        .iter()
        .position(|state| *state == page.stats.state)
        .ok_or(Unconfirmed)?;
        let next = page
            .next_uri
            .as_ref()
            .map(|uri| advance(t, &page.id, self.next.as_ref(), uri))
            .transpose()?;
        // A POST must yield the original queued cursor. The very first
        // queued GET may already be terminal. No retry URI is usable.
        let queued = next.as_ref().is_some_and(|cursor| !cursor.executing);
        if stage < self.state
            || (self.count == 1 && !queued)
            || (queued
                && (stage > 1
                    || page.data.is_some()
                    || page.columns.is_some()
                    || page.update_type.is_some()
                    || header != Header::Continue))
        {
            return Err(Unconfirmed);
        }
        self.state = stage;
        match header {
            Header::Continue if self.started.is_none() && !self.cleared => {}
            Header::Started(id)
                if query == Query::Begin && self.started.is_none_or(|prev| prev == id) =>
            {
                self.started = Some(id)
            }
            Header::Cleared if query == Query::Rollback => self.cleared = true,
            _ => return Err(Unconfirmed),
        }
        if let Some(update) = page.update_type {
            if Some(update.as_str()) != query.update_type() {
                return Err(Unconfirmed);
            }
            self.update = true;
        } else if self.update {
            return Err(Unconfirmed);
        }
        let control = query.update_type().is_some();
        if let Some(columns) = page.columns {
            if control {
                if !matches!(columns.as_slice(),[c] if c.matches("result","boolean")) {
                    return Err(Unconfirmed);
                }
            } else {
                let names = query.columns();
                if columns.len() != names.len()
                    || columns
                        .iter()
                        .zip(names)
                        .any(|(c, n)| !c.matches(n, "varchar"))
                {
                    return Err(Unconfirmed);
                }
            }
            self.described = true;
        } else if self.described {
            return Err(Unconfirmed);
        }
        if let Some(rows) = page.data {
            if !self.described {
                return Err(Unconfirmed);
            }
            if control {
                if self.control
                    || page.stats.state != "FINISHED"
                    || !matches!(rows.as_slice(),[row] if matches!(row.as_slice(),[Cell::Bool(true)]))
                {
                    return Err(Unconfirmed);
                }
                self.control = true;
            } else {
                let limit = query.max_rows() + usize::from(query == Query::Attest);
                if self.rows.len() + rows.len() > limit {
                    return Err(Unconfirmed);
                }
                for row in rows {
                    if row.len() != query.columns().len() {
                        return Err(Unconfirmed);
                    }
                    let fields = row
                        .into_iter()
                        .map(|cell| match cell {
                            Cell::Text(v)
                                if !v.is_empty()
                                    && v.len() <= 128
                                    && !v.chars().any(char::is_control) =>
                            {
                                Ok(v)
                            }
                            _ => Err(Unconfirmed),
                        })
                        .collect::<Result<Vec<_>>>()?;
                    self.rows.push(fields);
                }
            }
        }
        self.next = next;
        if self.next.is_none() {
            if page.stats.state != "FINISHED"
                || !self.described
                || self.update != control
                || self.control != control
                || self.started.is_some() != (query == Query::Begin)
                || self.cleared != (query == Query::Rollback)
            {
                return Err(Unconfirmed);
            }
            self.finished = true;
        }
        self.invalid = false;
        Ok(self.finished)
    }
}
#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
