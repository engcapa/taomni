//! A lost host reply must be resolved against the original ID. Only a
//! private opaque digest, request ID and effect marker survive in Core.
use super::super::{Result, denied, unavailable};
use crate::orchestration::store::{OrchestrationStore, now_ms};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use taomni_mail_api::local_calendar::{Event, INITIAL_VERSION, event_id};
use uuid::Uuid;
use zeroize::Zeroizing;

// These bytes belong to the v1 journal, independent of the serving Mail
// version. A host upgrade must not make a lost mutation receipt disappear.
const JOURNAL_VERSION: &str = INITIAL_VERSION;
const METHOD: &str = "personal.mail.device-calendar.v1";
const PRINCIPAL: &str = "desktop-human";

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Effect {
    Create,
    Remove,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Marker {
    effect: Effect,
    id: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration::personal_mail) struct Pending {
    request: String,
    marker: Marker,
    digest: String,
    pub started: i64,
}

fn hash(data: impl Serialize) -> String {
    let raw = Zeroizing::new(serde_json::to_vec(&data).expect("fixed calendar record"));
    hex::encode(Sha256::digest(raw.as_slice()))
}

fn scope(generation: &str, account: &str) -> String {
    hash((METHOD, JOURNAL_VERSION, generation, account))
}

impl Pending {
    pub fn new(account: &str, event: &Event, effect: Effect) -> Self {
        let marker = Marker {
            effect,
            id: event.id.clone(),
        };
        Self {
            request: Uuid::new_v4().to_string(),
            digest: hash((METHOD, JOURNAL_VERSION, account, &marker, event)),
            marker,
            started: now_ms(),
        }
    }
    pub fn matches(&self, account: &str, event: &Event) -> bool {
        event.id == self.marker.id
            && self.digest == hash((METHOD, JOURNAL_VERSION, account, &self.marker, event))
    }
    pub fn effect(&self) -> Effect {
        self.marker.effect
    }
    pub fn id(&self) -> &str {
        &self.marker.id
    }
}

pub(super) fn pending(s: &OrchestrationStore, account: &str) -> Result<Option<Pending>> {
    let mut stmt=s.conn.prepare(
        "SELECT request_id,created_at,args_hash,receipt_json FROM idempotency_keys
         WHERE generation=?1 AND principal_id=?2 AND command=?3 AND entity_ref=?4 AND state='in_flight'
         LIMIT 2"
    ).map_err(|_|unavailable())?;
    let rows = stmt
        .query_map(
            params![
                s.generation(),
                PRINCIPAL,
                METHOD,
                scope(s.generation(), account)
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .map_err(|_| unavailable())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| unavailable())?;
    if rows.is_empty() {
        return Ok(None);
    }
    let [(request, started, digest, envelope)] = rows.as_slice() else {
        return Err(denied());
    };
    let marker: Marker = serde_json::from_str(envelope).map_err(|_| denied())?;
    if !event_id(request)
        || !event_id(&marker.id)
        || *started <= 0
        || digest.len() != 64
        || !digest
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    {
        return Err(denied());
    }
    Ok(Some(Pending {
        request: request.clone(),
        started: *started,
        digest: digest.clone(),
        marker,
    }))
}

fn audit(s: &mut OrchestrationStore, item: &Pending, state: &str) -> Result<()> {
    s.append_event(
        None,
        "mail",
        1,
        "domain.personal.calendar",
        &json!({"effect":item.effect(),"desktopOnly":true,"deviceOnly":true,"status":state}),
        now_ms(),
    )
    .map_err(|_| unavailable())?;
    Ok(())
}

pub(super) fn prepare(s: &mut OrchestrationStore, account: &str, item: &Pending) -> Result<()> {
    if pending(s, account)?.is_some() {
        return Err(denied());
    }
    let row = serde_json::to_string(&item.marker).map_err(|_| unavailable())?;
    s.conn
        .execute(
            "INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,
         state,entity_ref,receipt_json,expires_at,created_at)
         VALUES(?1,?2,?3,?4,?5,'in_flight',?6,?7,?8,?9)",
            params![
                s.generation(),
                PRINCIPAL,
                METHOD,
                item.request,
                item.digest,
                scope(s.generation(), account),
                row,
                i64::MAX,
                item.started
            ],
        )
        .map_err(|_| unavailable())?;
    if pending(s, account)?.as_ref() != Some(item) {
        return Err(denied());
    }
    audit(s, item, "prepared")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Created,
    Removed,
    Present,
    Missing,
    Changed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Removed => "removed",
            Self::Present => "present",
            Self::Missing => "missing",
            Self::Changed => "changed",
        }
    }
}

pub(super) fn finish(
    s: &mut OrchestrationStore,
    account: &str,
    item: &Pending,
    status: Status,
) -> Result<()> {
    if pending(s, account)?.as_ref() != Some(item)
        || matches!(
            (item.effect(), status),
            (Effect::Create, Status::Removed) | (Effect::Remove, Status::Created)
        )
    {
        return Err(denied());
    }
    let count=s.conn.execute(
        "UPDATE idempotency_keys SET state='committed',receipt_json=?7,args_hash='',entity_ref=NULL,expires_at=?8
         WHERE generation=?1 AND principal_id=?2 AND command=?3 AND request_id=?4 AND args_hash=?5
           AND entity_ref=?6 AND state='in_flight'",
        params![s.generation(),PRINCIPAL,METHOD,item.request,item.digest,scope(s.generation(),account),
            json!({"status":status.label()}).to_string(),now_ms()+86_400_000]
    ).map_err(|_|unavailable())?;
    if count != 1 {
        return Err(denied());
    }
    audit(s, item, status.label())
}
