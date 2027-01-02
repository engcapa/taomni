//! Mediate each CEF request on its already authenticated page stream.
//! The only durable permission is an explicit, per-identity site denial.
use super::contexts::Root;
use crate::{session::media::Action, store::Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{Arc, Mutex},
};
use taomni_browser_routing::media::{Decision, Device, Session, Target};
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;

const FILE: &str = "site-denials-v1.json";
const MAX: usize = 1024;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Disk {
    schema: u32,
    rules: Vec<Rule>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: Uuid,
    identity: Uuid,
    target: Target,
}

fn invalid() -> io::Error {
    io::Error::other("invalid-device-request")
}
fn denied() -> RpcError {
    RpcError::new(ErrorCode::InvalidState, "browser-site-permission")
}

struct State {
    disk: Option<Disk>,
    store: Store,
}
impl State {
    fn load(store: &Store) -> io::Result<Disk> {
        let Some(raw) = store.read(FILE)? else {
            return Ok(Disk {
                schema: 1,
                rules: vec![],
            });
        };
        let value: Disk = serde_json::from_slice(&raw)?;
        let mut ids = BTreeSet::new();
        let mut targets = BTreeSet::new();
        if value.schema != 1
            || value.rules.len() > MAX
            || value.rules.iter().any(|r| {
                !r.target.valid()
                    || r.id.get_version_num() != 4
                    || r.identity.is_nil()
                    || !ids.insert(r.id)
                    || !targets.insert((r.identity, &r.target))
            })
        {
            return Err(invalid());
        }
        Ok(value)
    }

    fn change(
        &mut self,
        edit: impl FnOnce(&mut Vec<Rule>) -> Result<(), RpcError>,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        let mut disk = self.disk.clone().ok_or_else(denied)?;
        edit(&mut disk.rules)?;
        if disk.rules.len() > MAX {
            return Err(denied());
        }
        self.store.write(FILE, &disk, check)?;
        self.disk = Some(disk);
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Denials(Arc<Mutex<State>>);
impl Denials {
    pub fn open(store: &Store) -> Self {
        Self(Arc::new(Mutex::new(State {
            disk: State::load(store).ok(),
            store: store.clone(),
        })))
    }
    pub fn summary(&self, id: &str) -> Value {
        let Ok(data) = self.0.lock() else {
            return Value::Null;
        };
        let Some(disk) = &data.disk else {
            return Value::Null;
        };
        let Some(id) = Uuid::parse_str(id).ok() else {
            return Value::Null;
        };
        Value::Array(disk.rules.iter().filter(|r|r.identity==id)
            .map(|r| json!({"id":r.id,"origin":r.target.origin,"top":r.target.top,"device":r.target.device}))
            .collect())
    }
    pub fn clear(
        &self,
        identity: &str,
        rule: Uuid,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        let identity = Uuid::parse_str(identity).map_err(|_| denied())?;
        self.0.lock().map_err(|_| denied())?.change(
            |rules| {
                let index = rules
                    .iter()
                    .position(|r| r.identity == identity && r.id == rule)
                    .ok_or_else(denied)?;
                rules.remove(index);
                Ok(())
            },
            check,
        )
    }

    fn blocked(&self, identity: Uuid, target: &Target) -> bool {
        self.0.lock().ok().is_none_or(|data| {
            data.disk.as_ref().is_none_or(|d| {
                d.rules
                    .iter()
                    .any(|r| r.identity == identity && r.target == *target)
            })
        })
    }
    fn block(&self, identity: Uuid, target: Target) -> Result<(), RpcError> {
        if identity.is_nil() || !target.valid() {
            return Err(denied());
        }
        self.0.lock().map_err(|_| denied())?.change(
            |rules| {
                if !rules
                    .iter()
                    .any(|r| r.identity == identity && r.target == target)
                {
                    rules.push(Rule {
                        id: Uuid::new_v4(),
                        identity,
                        target,
                    });
                }
                Ok(())
            },
            || Ok(()),
        )
    }
}

struct Entry {
    target: Target,
    answer: Option<Action>,
    document: u32,
}

pub(super) struct Binding {
    session: Arc<Mutex<Session>>,
    rules: Option<Denials>,
    identity: Uuid,
    entries: BTreeMap<u32, Entry>,
}

impl Binding {
    pub(super) fn new(root: &Root, identity: Uuid, rules: Option<Denials>) -> Self {
        Self {
            session: root.devices.clone(),
            identity,
            rules,
            entries: Default::default(),
        }
    }
    fn decision(&self, target: &Target) -> io::Result<Decision> {
        let blocked = self
            .rules
            .as_ref()
            .is_some_and(|r| r.blocked(self.identity, target));
        Ok(self
            .session
            .lock()
            .map_err(|_| invalid())?
            .decision(target, blocked))
    }

    // Called after session packet validation. The two high bits are host-only
    // policy results. They cannot be set by the CEF child or by a website.
    pub(super) fn event(&mut self, data: &mut [u8]) -> io::Result<()> {
        if !matches!(data[3], 8 | 9) {
            return Ok(());
        }
        let value = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        let (w, document, request) = (value(12), value(16), value(20));
        if data[3] == 8 {
            let target = Target::parse(w, &data[28..]).ok_or_else(invalid)?;
            let policy = match self.decision(&target)? {
                Decision::Deny => 256,
                Decision::Session => 512,
                Decision::Ask => 0,
            };
            data[12..16].copy_from_slice(&(w | policy).to_le_bytes());
            self.entries.insert(
                request,
                Entry {
                    target,
                    answer: None,
                    document,
                },
            );
            return Ok(());
        }
        let entry = self.entries.get(&request).ok_or_else(invalid)?;
        let target = &entry.target;
        match (w, entry.answer) {
            (0, Some(Action::Block)) => {
                if let Some(rules) = &self.rules {
                    if rules.block(self.identity, target.clone()).is_err() {
                        // No permission was granted. Report persistence failure
                        // explicitly without disconnecting unrelated tabs.
                        data[12..16].copy_from_slice(&7u32.to_le_bytes());
                    }
                } else {
                    self.session
                        .lock()
                        .map_err(|_| invalid())?
                        .block(target.clone());
                }
            }
            (5 | 8 | 9, _) => {
                // A local veto must not become a durable site block. Drop
                // only the grant, preserving any concurrent private denial.
                self.session
                    .lock()
                    .map_err(|_| invalid())?
                    .revoke_grant(target);
            }
            (2, Some(Action::AllowSession)) => {
                self.session
                    .lock()
                    .map_err(|_| invalid())?
                    .started(target.clone());
            }
            _ => (),
        }
        if !matches!(w, 1 | 2 | 6 | 11) {
            self.entries.remove(&request);
        }
        Ok(())
    }

    pub(super) fn command(&mut self, data: &[u8]) -> io::Result<Option<Vec<u8>>> {
        if self.entries.is_empty() {
            return Ok(None);
        }
        let mut message: Value = serde_json::from_slice(data)?;
        if message["kind"] != "mediaDecision" {
            return Ok(None);
        }
        let request = message["request"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(invalid)?;
        let Some(entry) = self.entries.get(&request) else {
            return Ok(None);
        };
        if message["document"] != entry.document {
            return Err(invalid());
        }
        let mut action: Action = serde_json::from_value(message["action"].clone())?;
        let mut replacement = None;
        if action == Action::Revoke {
            self.session
                .lock()
                .map_err(|_| invalid())?
                .revoke_grant(&entry.target);
        } else if self.decision(&entry.target)? == Decision::Deny {
            message["action"] = "deny".into();
            action = Action::Deny;
            replacement = Some(serde_json::to_vec(&message)?);
        } else if entry.target.device == Device::Screen
            && matches!(action, Action::AllowOnce | Action::AllowSession)
        {
            return Err(invalid());
        }
        self.entries.get_mut(&request).unwrap().answer = Some(action);
        Ok(replacement)
    }
}

#[cfg(test)]
mod tests;
