//! Owner-only inspection of the account behind a verified login slot.
//! Keep selection, future credential rotation and provider limits untouched.
use super::{
    COMMAND, Login, OrchestrationError, OrchestrationService, OrchestrationStore, Request, Result,
    Value, hash, invalid, inventory, json, now_ms, params,
};
use crate::orchestration::{
    billing_identity::{self, Identity},
    billing_receipts::history::AccountInvoice,
    contract::ErrorCode,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use sha2::{Digest, Sha256};

mod gateway;
mod response_log;
mod response_prices;
mod rows;
const PAGE: u32 = 8;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    review: String,
    slot_ref: String,
    cursor: Option<Cursor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Cursor {
    offset: u32,
    checkpoint: String,
}

fn changed() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn resolve(
    service: &OrchestrationService,
    store: &OrchestrationStore,
    epoch: u64,
    req: &Request,
    query: &Query,
) -> Result<Login> {
    if query.slot_ref.len() != 64 || query.review.len() != 64 {
        return Err(invalid());
    }
    let snapshot = inventory(service, store, epoch, req, now_ms())?;
    if snapshot.response["review"] != query.review {
        return Err(changed());
    }
    let mut selected = snapshot
        .choices
        .into_iter()
        .filter(|(id, _)| id == &query.slot_ref);
    let login = selected.next().ok_or_else(changed)?.1.login;
    if selected.next().is_some() {
        return Err(invalid());
    }
    Ok(login)
}

#[derive(PartialEq, Eq)]
struct Key {
    dispatch: String,
    turn: String,
}

struct Page {
    keys: Vec<Key>,
    total: u32,
    offset: u32,
    digest: String,
}

impl Page {
    fn checkpoint(&self, offset: u32) -> String {
        hash(&json!([
            "taomni.account.turn-cursor.v1",
            self.digest,
            offset
        ]))
    }

    fn load(
        service: &OrchestrationService,
        store: &OrchestrationStore,
        epoch: u64,
        query: &Query,
        login: &Login,
    ) -> Result<Self> {
        let offset = query.cursor.as_ref().map_or(0, |c| c.offset);
        if let Some(cursor) = &query.cursor
            && (offset == 0 || offset % PAGE != 0 || cursor.checkpoint.len() != 64)
        {
            return Err(invalid());
        }
        let identity = &login.identity;
        // Only original reservation pins identify an account. The operator's
        // profile label, a new default login and an imported log do not.
        // Hash compact ledger metadata as a stream. Do not load the account's
        // signed envelopes or a list of every turn to construct a page.
        // For measured Codex dispatches, collect blockers once per account
        // read. Avoid scanning all effects for every reservation or turn.
        let mut stmt = store.conn.prepare(&format!(
            "WITH owned AS (
               SELECT DISTINCT dispatch_id FROM dispatch_billing_pins WHERE profile_generation=:generation
               AND json_extract(identity_json,'$.provider')=:provider
               AND json_extract(identity_json,'$.issuer')=:issuer
               AND json_extract(identity_json,'$.account')=:account)
             SELECT r.dispatch_id,r.turn_id,
               json_array(r.dispatch_id,r.turn_id,r.scope_key,r.state,r.reserved_nano,r.settled_nano,
                 r.reset_at_ms,r.updated_at_ms,d.created_at,
                 COALESCE(
                     (SELECT max(m.seq) FROM all_model_response_usage m WHERE m.dispatch_id=r.dispatch_id),
                     (SELECT seq FROM deepseek_response_usage x WHERE x.dispatch_id=r.dispatch_id)
                 ),
                 (SELECT max(b.rowid) FROM billing_turn_statements b
                   WHERE b.dispatch_id=r.dispatch_id AND b.reservation_turn_id=r.turn_id)),
                 EXISTS(SELECT 1 FROM usage_records u WHERE u.dispatch_id=r.dispatch_id),
                 CASE WHEN :provider='codex' AND EXISTS(SELECT 1 FROM model_response_usage m
                      WHERE m.dispatch_id=r.dispatch_id AND m.provider='codex')
                   THEN r.dispatch_id IN (
                     {incomplete} AND e.dispatch_id IN (SELECT dispatch_id FROM owned))
                 END
             FROM owned o JOIN dispatches d ON d.id=o.dispatch_id AND d.environment_id='local'
             JOIN budget_reservations r ON r.dispatch_id=o.dispatch_id
             ORDER BY d.created_at DESC,r.dispatch_id,r.turn_id,r.scope_key",
            incomplete = response_log::INCOMPLETE_REQUESTS
        )).map_err(|_|invalid())?;
        let mut stream = stmt
            .query(rusqlite::named_params! {
                ":generation": store.generation(),
                ":provider": identity.provider,
                ":issuer": identity.issuer,
                ":account": identity.account,
                ":now": now_ms(),
            })
            .map_err(|_| invalid())?;
        let mut digest = Sha256::new();
        digest.update(b"taomni.account.turns.v1\0");
        digest.update(query.review.as_bytes());
        digest.update(query.slot_ref.as_bytes());
        digest.update(billing_identity::authority_version());
        let mut prior: Option<Key> = None;
        let mut keys = Vec::new();
        let mut total = 0u32;
        while let Some(row) = stream.next().map_err(|_| invalid())? {
            let key = Key {
                dispatch: row.get(0).map_err(|_| invalid())?,
                turn: row.get(1).map_err(|_| invalid())?,
            };
            let meta: String = row.get(2).map_err(|_| invalid())?;
            digest.update(meta.as_bytes());
            // Reservations may be unchanged while a confirmed record is
            // imported, corrected or attached to a different native turn.
            if prior.as_ref().is_none_or(|p| p.dispatch != key.dispatch) {
                let has_logs = row.get::<_, bool>(3).map_err(|_| invalid())?;
                let incomplete: Option<bool> = row.get(4).map_err(|_| invalid())?;
                if !has_logs && incomplete == Some(true) {
                    digest.update(b"taomni.account.unlogged-incomplete.v1\0");
                }
                if has_logs || incomplete.is_some() {
                    response_log::checkpoint(
                        store,
                        &key.dispatch,
                        has_logs,
                        &mut digest,
                        service,
                        epoch,
                    )?;
                }
            }
            if prior.as_ref() == Some(&key) {
                continue;
            }
            if total % 128 == 0 && (service.vault_epoch() != epoch || service.is_vault_locked()) {
                return Err(changed());
            }
            if total >= offset && keys.len() < PAGE as usize {
                keys.push(Key {
                    dispatch: key.dispatch.clone(),
                    turn: key.turn.clone(),
                });
            }
            prior = Some(key);
            total = total.checked_add(1).ok_or_else(invalid)?;
        }
        let page = Self {
            keys,
            total,
            offset,
            digest: hex::encode(digest.finalize()),
        };
        if let Some(cursor) = &query.cursor
            && (offset >= total || cursor.checkpoint != page.checkpoint(offset))
        {
            return Err(changed());
        }
        Ok(page)
    }

    fn next(&self) -> Value {
        let end = self.offset + self.keys.len() as u32;
        if end == self.total {
            Value::Null
        } else {
            json!({"offset":end,"checkpoint":self.checkpoint(end)})
        }
    }
}

#[derive(PartialEq, Eq)]
struct Envelope {
    revision: i64,
    received: i64,
    raw: String,
}

impl Envelope {
    fn latest(store: &OrchestrationStore, key: &Key) -> Result<Option<Self>> {
        store
            .conn
            .query_row(
                "SELECT revision,received_at_ms,
             CASE WHEN length(CAST(envelope AS BLOB))<=?3 THEN envelope END
             FROM billing_turn_statements WHERE dispatch_id=?1 AND reservation_turn_id=?2
             ORDER BY revision DESC LIMIT 1",
                params![
                    key.dispatch,
                    key.turn,
                    billing_identity::MAX_ENVELOPE as i64
                ],
                |r| {
                    Ok(Self {
                        revision: r.get(0)?,
                        received: r.get(1)?,
                        raw: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|_| invalid())
    }
}

pub(super) fn read(
    service: &OrchestrationService,
    epoch: u64,
    req: &Request,
    query: &Query,
) -> Result<Value> {
    let (login, page, envelopes) = {
        let store = service.store_guard()?;
        let login = resolve(service, &store, epoch, req, query)?;
        let page = Page::load(service, &store, epoch, query, &login)?;
        let envelopes = page
            .keys
            .iter()
            .map(|key| Envelope::latest(&store, key))
            .collect::<Result<Vec<_>>>()?;
        (login, page, envelopes)
    };
    let mut checked = Vec::new();
    for envelope in &envelopes {
        drop(service.authority_guard(COMMAND, epoch)?);
        checked.push(
            envelope
                .as_ref()
                .map(|v| AccountInvoice::verify(&v.raw))
                .transpose()?,
        );
    }

    // Re-open the authorized slots and read current reservation statuses
    // after signature verification. The same account under a new credential
    // cannot replace the original target of an in-flight request.
    let store = service.store_guard()?;
    if resolve(service, &store, epoch, req, query)? != login {
        return Err(changed());
    }
    let fresh = Page::load(service, &store, epoch, query, &login)?;
    if fresh.digest != page.digest || fresh.keys != page.keys {
        return Err(changed());
    }
    let mut items = Vec::new();
    for ((key, raw), invoice) in page.keys.iter().zip(envelopes).zip(checked) {
        if service.vault_epoch() != epoch
            || service.is_vault_locked()
            || Envelope::latest(&store, key)? != raw
        {
            return Err(changed());
        }
        items.push(rows::project(&store, key, &login.identity, raw, invoice)?);
    }
    Ok(json!({
        "generation":req.generation,"provider":req.provider,
        "slotRef":query.slot_ref,"review":query.review,
        "accountAlias":login.identity.account_alias(&req.generation),
        "offset":page.offset,"total":page.total,"items":items,"next":page.next()
    }))
}
