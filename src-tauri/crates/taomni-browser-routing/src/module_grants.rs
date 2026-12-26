//! Decisions for previously registered, read-only module operations. No paths,
//! Vault credentials, window handles or callbacks enter the durable ledger.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
const MAX_ROWS: usize = 16_384;
const MAX_PENDING: usize = 256;
pub const REVIEW_MS: u64 = 120_000;
pub const SESSION_MS: u64 = 12 * 60 * 60 * 1000;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Key {
    pub module: String,
    pub capability: String,
    pub identity: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub key: Key,
    pub version_at_grant: String,
    pub granted_at: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ledger {
    pub grants: Vec<Grant>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub key: Key,
    pub version: String,
    pub generation: String,
    pub caller: String,
    pub request_id: String,
    pub resource: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duration {
    Once,
    Session,
    Persistent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Current,
    Existing,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Review(String),
    Ready(String),
    Pending,
    Consumed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    request: Request,
    until: u64,
    members: Vec<(String, u64)>,
    ready: bool,
}
#[derive(Default, Clone, Debug)]
pub struct Book {
    held: BTreeMap<String, Held>,
    used: Vec<(Request, u64)>,
    rev: BTreeMap<Key, u64>,
    session: BTreeMap<Key, (Grant, u64)>,
}
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}
fn regular(id: &str) -> bool {
    valid(id) && id.starts_with("idn-")
}
impl Key {
    fn valid(&self) -> bool {
        self.module.starts_with("taomni-plugin-")
            && valid(&self.module)
            && valid(&self.capability)
            && regular(&self.identity)
    }
    fn for_id(&self, id: &str) -> Self {
        Self {
            identity: id.into(),
            ..self.clone()
        }
    }
}
impl Ledger {
    pub fn validate(&self) -> Result<(), &'static str> {
        let mut keys = BTreeSet::new();
        if self.grants.len() > MAX_ROWS
            || self
                .grants
                .iter()
                .any(|g| !g.key.valid() || g.version_at_grant.len() > 128 || !keys.insert(&g.key))
        {
            return Err("module-grants-invalid");
        }
        Ok(())
    }
}
impl Book {
    fn revision(&self, k: &Key) -> u64 {
        *self.rev.get(k).unwrap_or(&0)
    }
    fn sweep(&mut self, now: u64) {
        self.held.retain(|_, q| q.until > now);
        self.used.retain(|(_, t)| *t > now);
        self.session.retain(|_, (_, t)| *t > now);
    }
    /// The caller authenticates the module, generation and physically regular
    /// context first. Authority is keyed by registration ID, not module version.
    pub fn begin(
        &mut self,
        disk: &Ledger,
        request: Request,
        active: &[String],
        nonce: String,
        now: u64,
    ) -> Result<Admission, &'static str> {
        self.sweep(now);
        disk.validate()?;
        if !request.key.valid()
            || !valid(&request.request_id)
            || !valid(&nonce)
            || request.version.len() > 128
            || request.caller.is_empty()
            || request.resource.is_empty()
            || request.generation.is_empty()
            || !active.contains(&request.key.identity)
            || active.iter().any(|id| !regular(id))
            || active.len() > 256
        {
            return Err("module-grant-context");
        }
        let same = |r: &Request| {
            r.caller == request.caller
                && r.request_id == request.request_id
                && r.generation == request.generation
        };
        if let Some((r, _)) = self.used.iter().find(|(r, _)| same(r)) {
            return if r == &request {
                Ok(Admission::Consumed)
            } else {
                Err("module-request-conflict")
            };
        }
        if let Some((_, q)) = self.held.iter().find(|(_, q)| same(&q.request)) {
            return if q.request == request {
                Ok(Admission::Pending)
            } else {
                Err("module-request-conflict")
            };
        }
        if self.held.len() >= MAX_PENDING || self.held.contains_key(&nonce) {
            return Err("module-grant-busy");
        }
        let persistent = disk.grants.iter().any(|g| g.key == request.key);
        let lifetime = self.session.get(&request.key).map(|(_, t)| *t);
        let authorized = persistent || lifetime.is_some();
        let until = if persistent {
            now.saturating_add(REVIEW_MS)
        } else {
            lifetime
                .unwrap_or(u64::MAX)
                .min(now.saturating_add(REVIEW_MS))
        };
        let unique: BTreeSet<_> = active.iter().collect();
        let members = unique
            .into_iter()
            .map(|id| (id.clone(), self.revision(&request.key.for_id(id))))
            .collect();
        self.held.insert(
            nonce.clone(),
            Held {
                request,
                until,
                members,
                ready: authorized,
            },
        );
        Ok(if authorized {
            Admission::Ready(nonce)
        } else {
            Admission::Review(nonce)
        })
    }
    pub fn deny(&mut self, ticket: &str, now: u64) {
        if let Some(q) = self.held.remove(ticket) {
            self.remember(q.request, now);
        }
    }
    fn remember(&mut self, request: Request, now: u64) {
        if self.used.len() >= 2048 {
            self.used.remove(0);
        }
        self.used.push((request, now.saturating_add(REVIEW_MS)));
    }
    /// Clone and persist the proposed ledger before installing either proposal
    /// in the owner. A storage failure must not grant even a single use.
    pub fn approve(
        &mut self,
        disk: &mut Ledger,
        ticket: &str,
        duration: Duration,
        extent: Extent,
        active: &[String],
        now: u64,
    ) -> Result<(), &'static str> {
        self.sweep(now);
        let q = self.held.get(ticket).ok_or("module-grant-expired")?;
        if q.ready {
            return Err("module-grant-resolved");
        }
        if duration == Duration::Once && extent != Extent::Current {
            return Err("module-grant-scope");
        }
        let ask = q.request.clone();
        let mut rows = Vec::new();
        for (id, v) in &q.members {
            if extent == Extent::Current && id != &ask.key.identity {
                continue;
            }
            let key = ask.key.for_id(id);
            if !active.contains(id) || self.revision(&key) != *v {
                return Err("module-grant-changed");
            }
            rows.push(Grant {
                key,
                version_at_grant: ask.version.clone(),
                granted_at: now,
            });
        }
        if rows.is_empty() {
            return Err("module-grant-context");
        }
        if duration == Duration::Persistent
            && disk.grants.len()
                + rows
                    .iter()
                    .filter(|row| !disk.grants.iter().any(|g| g.key == row.key))
                    .count()
                > MAX_ROWS
        {
            return Err("module-grants-full");
        }
        for row in rows {
            match duration {
                Duration::Once => {}
                Duration::Session => {
                    self.session
                        .insert(row.key.clone(), (row, now.saturating_add(SESSION_MS)));
                }
                Duration::Persistent => {
                    disk.grants.retain(|g| g.key != row.key);
                    disk.grants.push(row);
                }
            }
        }
        self.held
            .get_mut(ticket)
            .ok_or("module-grant-expired")?
            .ready = true;
        Ok(())
    }
    /// Called at the publication boundary, not at dialog close. Revoking,
    /// disabling an identity/module, moving the source or reusing a request
    /// after completion cannot deliver an old read.
    pub fn take(
        &mut self,
        ticket: &str,
        request: &Request,
        active: &[String],
        now: u64,
    ) -> Result<(), &'static str> {
        self.sweep(now);
        let q = self.held.get(ticket).ok_or("module-grant-expired")?;
        if !q.ready
            || &q.request != request
            || !active.contains(&request.key.identity)
            || !q
                .members
                .iter()
                .any(|(id, v)| id == &request.key.identity && *v == self.revision(&request.key))
        {
            return Err("module-grant-changed");
        }
        let q = self.held.remove(ticket).unwrap();
        self.remember(q.request, now);
        Ok(())
    }
    pub fn revoke(&mut self, disk: &mut Ledger, key: &Key) -> Result<(), &'static str> {
        if !key.valid() {
            return Err("module-grant-context");
        }
        disk.grants.retain(|g| &g.key != key);
        self.session.remove(key);
        let v = self.rev.entry(key.clone()).or_default();
        *v = v.saturating_add(1);
        Ok(())
    }
    pub fn session_rows(&mut self, now: u64) -> Vec<Grant> {
        self.sweep(now);
        self.session.values().map(|(g, _)| g.clone()).collect()
    }
    pub fn invalidate_identity(&mut self, id: &str) {
        self.held.retain(|_, q| q.request.key.identity != id);
        self.session.retain(|k, _| k.identity != id);
    }
}
#[cfg(test)]
mod tests;
