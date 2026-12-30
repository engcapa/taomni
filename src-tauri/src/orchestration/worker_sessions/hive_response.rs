//! Common HTTP framing and coordinator identities. Both protocol families
//! reject every product-specific response header outside the selected pair.
use super::{
    Failure,
    verified_http::{MAX_BYTES, unique},
};
use Failure::{Permissions, Unconfirmed};
use hyper::{HeaderMap, StatusCode, Version};
use std::collections::BTreeSet;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;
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
    start: &str,
    clear: &str,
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
            ) || ((key.starts_with("x-presto-") || key.starts_with("x-trino-"))
                && key != start
                && key != clear)
        })
        || (h.contains_key("content-encoding") && unique(h, "content-encoding") != Some("identity"))
    {
        return Err(Unconfirmed);
    }
    if stop {
        return (status == StatusCode::NO_CONTENT
            && !h.contains_key(start)
            && !h.contains_key(clear)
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
    if h.contains_key(start) {
        let raw = unique(h, start).ok_or(Unconfirmed)?;
        let id = Uuid::parse_str(raw).map_err(|_| Unconfirmed)?;
        if h.contains_key(clear)
            || id.to_string() != raw
            || id.get_version_num() != 4
            || !matches!(raw.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
        {
            return Err(Unconfirmed);
        }
        Ok(Header::Started(id))
    } else if h.contains_key(clear) {
        (unique(h, clear) == Some("true"))
            .then_some(Header::Cleared)
            .ok_or(Unconfirmed)
    } else {
        Ok(Header::Continue)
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

#[derive(Default)]
pub(super) struct Queries {
    coordinator: Option<String>,
    ids: BTreeSet<String>,
}
impl Queries {
    pub(super) fn reserve(&mut self, id: &str) -> Result<()> {
        let host = coordinator(id)?;
        if self.coordinator.as_ref().is_some_and(|h| h != host) || !self.ids.insert(id.into()) {
            return Err(Unconfirmed);
        }
        self.coordinator = Some(host.into());
        Ok(())
    }
}
