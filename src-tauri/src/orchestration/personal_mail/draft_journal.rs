//! A local creation interrupted between the Mail host and Core must never be
//! replayed. Keep one opaque pending record per account, resolvable only by a
//! later explicit read of that exact host draft. No message or route in Core.
use super::{Result, denied, unavailable};
use crate::orchestration::store::{OrchestrationStore, now_ms};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

const METHOD: &str = "personal.mail.local-draft.v1";
const PRINCIPAL: &str = "desktop-human";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Pending {
    pub id: Uuid,
    pub started: i64,
    pub digest: String,
}

fn scope(generation: &str, account: &str) -> String {
    let encoded =
        Zeroizing::new(serde_json::to_vec(&(METHOD, generation, account)).expect("string tuple"));
    hex::encode(Sha256::digest(encoded.as_slice()))
}

pub(super) fn digest(id: Uuid, account: &str, to: &str, subject: &str, text: &str) -> String {
    let encoded = Zeroizing::new(
        serde_json::to_vec(&(METHOD, id.to_string(), account, to, subject, text))
            .expect("string tuple"),
    );
    hex::encode(Sha256::digest(encoded.as_slice()))
}

fn event(s: &mut OrchestrationStore, status: &str) -> Result<()> {
    s.append_event(
        None,
        "mail",
        1,
        "domain.personal.draft",
        &json!({
            "action":"mail.draft","desktopOnly":true,"status":status
        }),
        now_ms(),
    )
    .map_err(|_| unavailable())?;
    Ok(())
}

pub(super) fn pending(s: &OrchestrationStore, account: &str) -> Result<Option<Pending>> {
    let mut query=s.conn.prepare(
        "SELECT request_id,created_at,args_hash FROM idempotency_keys
         WHERE generation=?1 AND principal_id=?2 AND command=?3 AND entity_ref=?4 AND state='in_flight'
         LIMIT 2"
    ).map_err(|_|unavailable())?;
    let rows = query
        .query_map(
            params![
                s.generation(),
                PRINCIPAL,
                METHOD,
                scope(s.generation(), account)
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .map_err(|_| unavailable())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| unavailable())?;
    if rows.is_empty() {
        return Ok(None);
    }
    let [(raw, started, digest)] = rows.as_slice() else {
        return Err(denied());
    };
    let id = Uuid::parse_str(raw).map_err(|_| denied())?;
    if id.get_version_num() != 4
        || id.to_string() != *raw
        || *started <= 0
        || digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(denied());
    }
    Ok(Some(Pending {
        id,
        started: *started,
        digest: digest.clone(),
    }))
}

pub(super) fn prepare(s: &mut OrchestrationStore, account: &str, item: &Pending) -> Result<()> {
    if pending(s, account)?.is_some() {
        return Err(denied());
    }
    s.conn.execute(
        "INSERT INTO idempotency_keys
         (generation,principal_id,command,request_id,args_hash,state,entity_ref,expires_at,created_at)
         VALUES(?1,?2,?3,?4,?5,'in_flight',?6,?7,?8)",
        params![s.generation(),PRINCIPAL,METHOD,item.id.to_string(),item.digest,
            scope(s.generation(),account),i64::MAX,item.started],
    ).map_err(|_|unavailable())?;
    if pending(s, account)?.as_ref() != Some(item) {
        return Err(denied());
    }
    event(s, "prepared")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Saved,
    Matched,
    Missing,
    Changed,
}
impl Outcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Matched => "matched",
            Self::Missing => "missing",
            Self::Changed => "changed",
        }
    }
}

pub(super) fn finish(
    s: &mut OrchestrationStore,
    account: &str,
    item: &Pending,
    result: Outcome,
) -> Result<()> {
    if pending(s, account)?.as_ref() != Some(item) {
        return Err(denied());
    }
    let count=s.conn.execute(
        "UPDATE idempotency_keys SET state='committed', receipt_json=?7, args_hash='',entity_ref=NULL,expires_at=?8
         WHERE generation=?1 AND principal_id=?2 AND command=?3 AND request_id=?4
          AND args_hash=?5 AND entity_ref=?6 AND state='in_flight'",
        params![s.generation(),PRINCIPAL,METHOD,item.id.to_string(),item.digest,scope(s.generation(),account),
            json!({"status":result.label()}).to_string(),now_ms()+86_400_000]
    ).map_err(|_|unavailable())?;
    if count != 1 {
        return Err(denied());
    }
    event(s, result.label())
}
