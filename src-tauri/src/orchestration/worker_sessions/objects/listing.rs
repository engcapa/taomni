//! Only approved relative names and lengths leave the transport. Pagination
//! tokens, owner metadata and endpoint details are never worker capabilities.
use super::{MAX_SIZE, Pin, component};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    search_projection::{restricted, sensitive_name},
    worker_sessions::{self, denied},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroize;

#[cfg(target_os = "linux")]
mod xml;
#[cfg(target_os = "linux")]
pub(super) use xml::parse;

#[cfg(all(test, target_os = "linux"))]
mod tests;
#[cfg(target_os = "linux")]
pub(super) const MAX_XML: usize = 256 * 1024;
const PAGE: usize = 8;
const TOTAL: usize = 32;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Limits {
    max_keys: usize,
    max_pages: usize,
}

fn allowed(name: &str) -> bool {
    (1..=512).contains(&name.len())
        && name.split('/').all(component)
        && !sensitive_name(name)
        && !restricted(name, &EphemeralSecretFilter::new(0, Vec::new()))
}

impl Limits {
    pub(super) fn valid(&self, prefix: &str) -> bool {
        (1..=4).contains(&self.max_pages)
            && (1..=TOTAL.min(self.max_pages * PAGE)).contains(&self.max_keys)
            && prefix.len() <= 384
            && prefix.strip_suffix('/').is_some_and(allowed)
    }
}

#[derive(Serialize)]
pub(super) struct Entry {
    name: String,
    bytes: u64,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.name.zeroize();
    }
}

#[derive(Default)]
pub(in crate::orchestration::worker_sessions) struct Listing {
    items: Vec<Entry>,
    pages: usize,
    more: bool,
}

impl Listing {
    fn valid(&self, pin: &Pin, limits: &Limits) -> bool {
        limits.valid(&pin.prefix)
            && (1..=limits.max_pages).contains(&self.pages)
            && self.items.len() <= limits.max_keys
            && self.items.len() <= self.pages * PAGE
            && self.items.iter().all(|e| {
                allowed(&e.name) && e.bytes <= MAX_SIZE && pin.prefix.len() + e.name.len() <= 512
            })
            && self.items.windows(2).all(|w| w[0].name < w[1].name)
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        pin: &Pin,
        id: &str,
        action: &str,
    ) -> worker_sessions::Result<Value> {
        let limits = pin.list.as_ref().ok_or_else(denied)?;
        if action != worker_sessions::OBJECT_LIST
            || !self.valid(pin, limits)
            || self.more && (self.pages < limits.max_pages && self.items.len() < limits.max_keys)
        {
            return Err(denied());
        }
        Ok(
            json!({"operationId":id,"action":action,"items":self.items,"pages":self.pages,"hasMore":self.more}),
        )
    }
}

#[cfg(target_os = "linux")]
use super::super::Failure;
#[cfg(target_os = "linux")]
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
pub(super) struct Batch {
    entries: Vec<Entry>,
    marker: Option<Zeroizing<String>>,
}

#[cfg(target_os = "linux")]
pub(super) struct Query<'a> {
    pub limit: usize,
    pub marker: Option<&'a str>,
}

#[cfg(target_os = "linux")]
impl Query<'_> {
    pub(super) fn valid(&self, pin: &Pin) -> bool {
        pin.list
            .as_ref()
            .is_some_and(|limits| (1..=PAGE.min(limits.max_keys)).contains(&self.limit))
            && self.marker.is_none_or(|m| {
                !m.is_empty() && m.len() <= 2048 && m.bytes().all(|c| c.is_ascii_graphic())
            })
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct Pages {
    listing: Listing,
    credential: Option<Zeroizing<[u8; 32]>>,
    tokens: Vec<Zeroizing<String>>,
}

#[cfg(target_os = "linux")]
impl Pages {
    pub(super) fn bind(&mut self, secret: &str) -> Result<(), Failure> {
        use sha2::{Digest, Sha256};
        let digest = Zeroizing::new(<[u8; 32]>::from(Sha256::digest(secret.as_bytes())));
        if secret.is_empty() || self.credential.as_ref().is_some_and(|c| c != &digest) {
            return Err(Failure::Revoked);
        }
        self.credential = Some(digest);
        Ok(())
    }

    pub(super) fn query(&self, pin: &Pin) -> Result<Query<'_>, Failure> {
        let config = pin
            .list
            .as_ref()
            .filter(|v| v.valid(&pin.prefix))
            .ok_or(Failure::Revoked)?;
        if self.listing.pages >= config.max_pages
            || self.listing.items.len() >= config.max_keys
            || self.listing.pages > 0 && !self.listing.more
        {
            return Err(Failure::Failed);
        }
        Ok(Query {
            limit: PAGE.min(config.max_keys - self.listing.items.len()),
            marker: self.tokens.last().map(|s| s.as_str()),
        })
    }
    pub(super) fn append(
        &mut self,
        pin: &Pin,
        mut page: Batch,
        principal: &str,
        secret: &str,
    ) -> Result<bool, Failure> {
        self.bind(secret)?;
        let request = self.query(pin)?;
        if page.entries.len() > request.limit
            || page
                .entries
                .iter()
                .any(|e| e.name.contains(secret) || e.name.contains(principal))
            || page
                .marker
                .as_ref()
                .is_some_and(|m| self.tokens.iter().any(|token| m.as_str() == token.as_str()))
        {
            return Err(Failure::Failed);
        }
        let limits = pin.list.as_ref().ok_or(Failure::Revoked)?;
        self.listing.items.append(&mut page.entries);
        self.listing.pages += 1;
        self.listing.more = page.marker.is_some();
        if let Some(token) = page.marker {
            self.tokens.push(token);
        }
        if !self.listing.valid(pin, limits) {
            return Err(Failure::Failed);
        }
        Ok(self.listing.more
            && self.listing.pages < limits.max_pages
            && self.listing.items.len() < limits.max_keys)
    }
    pub(super) fn finish(self) -> Listing {
        self.listing
    }
}
