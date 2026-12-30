//! Only Trino 484's inline HTTP/1.1 statement protocol. The coordinator
//! supplies a cursor, never a destination. No opaque URI is passed to hyper.
use super::super::verified_http::{MAX_BYTES, unique};
use super::{Failure, Target, catalog::Query};
use Failure::{Permissions, Unconfirmed};
use hyper::{HeaderMap, StatusCode, Version};
use serde::{Deserialize, de::IgnoredAny};
use std::collections::BTreeSet;
use uuid::Uuid;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;
pub(super) const MAX_PAGES: usize = 20;
const START: &str = "x-trino-started-transaction-id";
const CLEAR: &str = "x-trino-clear-transaction-id";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Header {
    Continue,
    Started(Uuid),
    Cleared,
}

pub(super) fn headers(
    status: StatusCode,
    version: Version,
    h: &HeaderMap,
    stop: bool,
) -> Result<Header> {
    if matches!(status, StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED) {
        return Err(Permissions);
    }
    if version != Version::HTTP_11
        || h.keys().any(|key| {
            let key = key.as_str();
            matches!(
                key,
                "location"
                    | "content-range"
                    | "refresh"
                    | "set-cookie"
                    | "trailer"
                    | "upgrade"
                    | "proxy-authenticate"
                    | "www-authenticate"
            ) || key.starts_with("x-presto-")
                || (key.starts_with("x-trino-") && !matches!(key, START | CLEAR))
        })
        || (h.contains_key("content-encoding") && unique(h, "content-encoding") != Some("identity"))
    {
        return Err(Unconfirmed);
    }
    if stop {
        return (status == StatusCode::NO_CONTENT
            && !h.contains_key(START)
            && !h.contains_key(CLEAR)
            && !h.contains_key("transfer-encoding")
            && (!h.contains_key("content-length") || unique(h, "content-length") == Some("0")))
        .then_some(Header::Continue)
        .ok_or(Unconfirmed);
    }
    let media = unique(h, "content-type").and_then(|value| value.split(';').next());
    if status != StatusCode::OK
        || media != Some("application/json")
        || (h.contains_key("transfer-encoding")
            && (h.contains_key("content-length")
                || unique(h, "transfer-encoding") != Some("chunked")))
        || (h.contains_key("content-length")
            && !unique(h, "content-length")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|size| (1..=MAX_BYTES).contains(&size)))
    {
        return Err(Unconfirmed);
    }
    if h.contains_key(START) {
        let raw = unique(h, START).ok_or(Unconfirmed)?;
        let id = Uuid::parse_str(raw).map_err(|_| Unconfirmed)?;
        if h.contains_key(CLEAR)
            || id.to_string() != raw
            || id.get_version_num() != 4
            || !matches!(raw.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
        {
            return Err(Unconfirmed);
        }
        Ok(Header::Started(id))
    } else if h.contains_key(CLEAR) {
        (unique(h, CLEAR) == Some("true"))
            .then_some(Header::Cleared)
            .ok_or(Unconfirmed)
    } else {
        Ok(Header::Continue)
    }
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
    data: Option<Vec<Vec<String>>>,
    stats: Stats,
    error: Option<IgnoredAny>,
    warnings: Vec<IgnoredAny>,
    update_type: Option<String>,
    update_count: Option<IgnoredAny>,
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
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Argument {
    kind: String,
    value: u64,
}
impl Column {
    fn matches(&self, name: &str) -> bool {
        self.name == name
            && self.kind == "varchar"
            && self.type_signature.raw_type == "varchar"
            && matches!(self.type_signature.arguments.as_slice(),[arg] if arg.kind=="LONG" && arg.value==2147483647)
    }
}

fn coordinator(id: &str) -> Result<&str> {
    let parts: Vec<_> = id.split('_').collect();
    let [day, time, index, host] = parts.as_slice() else {
        return Err(Unconfirmed);
    };
    if day.len() != 8
        || time.len() != 6
        || index.len() != 5
        || ![day, time, index]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
        || host.len() != 5
        || !host
            .bytes()
            .all(|c| b"abcdefghijkmnpqrstuvwxyz23456789".contains(&c))
    {
        return Err(Unconfirmed);
    }
    Ok(*host)
}

struct Cursor {
    executing: bool,
    token: usize,
    path: Zeroizing<String>,
}

fn advance(t: &Target, id: &str, old: Option<&Cursor>, next: &str) -> Result<Cursor> {
    let root = format!("https://{}:{}/v1/statement/", t.host, t.port);
    let parts: Vec<_> = next
        .strip_prefix(&root)
        .ok_or(Unconfirmed)?
        .split('/')
        .collect();
    let [phase, query, slug, raw] = parts.as_slice() else {
        return Err(Unconfirmed);
    };
    if *query != id
        || !slug
            .strip_prefix('y')
            .is_some_and(|raw| super::digest(raw, 40))
    {
        return Err(Unconfirmed);
    }
    let executing = match *phase {
        "queued" => false,
        "executing" => true,
        _ => return Err(Unconfirmed),
    };
    let token = match old {
        None if !executing => 1,
        Some(prev) if prev.executing == executing => prev.token + 1,
        Some(prev) if !prev.executing && executing => 0,
        _ => return Err(Unconfirmed),
    };
    if *raw != token.to_string() {
        return Err(Unconfirmed);
    }
    Ok(Cursor {
        executing,
        token,
        path: Zeroizing::new(format!("/v1/statement/{phase}/{id}/{slug}/{token}")),
    })
}

#[derive(Default)]
pub(super) struct Queries {
    coordinator: Option<String>,
    ids: BTreeSet<String>,
}
impl Queries {
    fn reserve(&mut self, id: &str) -> Result<()> {
        let host = coordinator(id)?;
        if self.coordinator.as_ref().is_some_and(|h| h != host) || !self.ids.insert(id.into()) {
            return Err(Unconfirmed);
        }
        self.coordinator = Some(host.into());
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Pages {
    id: Option<String>,
    next: Option<Cursor>,
    started: Option<Uuid>,
    cleared: bool,
    described: bool,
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
        if page.error.is_some() || !page.warnings.is_empty() || page.update_count.is_some() {
            return Err(Unconfirmed);
        }
        if let Some(id) = &self.id {
            if *id != page.id {
                return Err(Unconfirmed);
            }
        } else {
            seen.reserve(&page.id)?;
            self.id = Some(page.id.clone());
        }
        let stage = [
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
        let executing = self.next.as_ref().is_some_and(|cursor| cursor.executing);
        if stage < self.state
            || (!executing
                && (stage != 0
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
        if let Some(columns) = page.columns {
            let names = query.columns();
            if columns.len() != names.len() || columns.iter().zip(names).any(|(c, n)| !c.matches(n))
            {
                return Err(Unconfirmed);
            }
            self.described = true;
        } else if self.described {
            return Err(Unconfirmed);
        }
        if let Some(rows) = page.data {
            if !self.described
                || self.rows.len() + rows.len() > query.max_rows()
                || rows.iter().any(|row| {
                    row.len() != query.columns().len()
                        || row.iter().any(|s| {
                            s.is_empty() || s.len() > 128 || s.chars().any(char::is_control)
                        })
                })
            {
                return Err(Unconfirmed);
            }
            self.rows.extend(rows);
        }
        self.next = if let Some(uri) = page.next_uri {
            Some(advance(t, &page.id, self.next.as_ref(), &uri)?)
        } else {
            if !executing
                || page.stats.state != "FINISHED"
                || !self.described
                || self.update != query.update_type().is_some()
                || self.started.is_some() != (query == Query::Begin)
                || self.cleared != (query == Query::Rollback)
            {
                return Err(Unconfirmed);
            }
            self.finished = true;
            None
        };
        self.invalid = false;
        Ok(self.finished)
    }
}
#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
