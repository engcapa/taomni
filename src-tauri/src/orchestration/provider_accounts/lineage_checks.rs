//! Validate all observed and explicitly reviewed intermediate logins
//! against the same account and the original dispatch pins.
use super::*;
pub(super) fn distinct(spans: &[Record], now: i64) -> Result<()> {
    if !(2..=8).contains(&spans.len()) {
        return Err(invalid());
    }
    let mut slots = BTreeSet::new();
    let mut witnesses = BTreeSet::new();
    let mut proofs = BTreeSet::new();
    let anchor = &spans[0].login.identity;
    let mut last = 0;
    for (i, item) in spans.iter().enumerate() {
        let login = &item.login;
        let id = &login.identity;
        if id.issuer != anchor.issuer
            || id.key_id != anchor.key_id
            || id.provider != anchor.provider
            || id.account != anchor.account
            || id.instance != anchor.instance
            || id.generation <= last
            || !id.trusted()
            || login.ceiling.is_some()
            || login.slot.is_none() && i != 0
            || login
                .slot
                .as_deref()
                .is_some_and(|s| !crate::orchestration::provider_accounts::valid_slot(s))
            || crate::orchestration::model_gateway::reserved_slot(login.slot.as_deref())
            || !slots.insert(&login.slot)
            || !proofs.insert(&id.proof_id)
            || !witnesses.insert(&login.witness)
            || match &item.usage {
                Some(used) => {
                    used.first < 0
                        || used.first > used.last
                        || used.last > now
                        || used.first_claim < 1
                        || used.first_claim > used.last_claim
                }
                None => i == 0 || i + 1 == spans.len(),
            }
        {
            return Err(invalid());
        }
        last = id.generation;
    }
    Ok(())
}

pub(super) fn unambiguous(s: &OrchestrationStore, spans: &[Record]) -> Result<()> {
    let ids = spans
        .iter()
        .map(|v| {
            Ok(json!([
                v.login.identity.generation,
                serde_json::to_string(&v.login.identity).map_err(|_| invalid())?,
                v.login.slot.as_ref().map(|slot| json!(slot).to_string())
            ]))
        })
        .collect::<Result<Vec<_>>>()?;
    let id = &spans[0].login.identity;
    // A second exact-generation source on an unrelated run cannot be
    // mistaken for the approved one. Do not use a short account alias.
    let conflict:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM dispatch_billing_pins p
           JOIN json_each(?1) x ON json_extract(x.value,'$[0]')=json_extract(p.identity_json,'$.generation')
           LEFT JOIN settings l ON l.key='provider.slot.v1.' || p.dispatch_id
         WHERE p.profile_generation=?2 AND json_extract(p.identity_json,'$.provider')=?3
           AND json_extract(p.identity_json,'$.issuer')=?4 AND json_extract(p.identity_json,'$.instance')=?5
           AND (p.identity_json IS NOT json_extract(x.value,'$[1]') OR l.value_json IS NOT json_extract(x.value,'$[2]')))",
        params![json!(ids).to_string(),s.generation(),id.provider,id.issuer,id.instance],|r|r.get(0))
        .map_err(|_|invalid())?;
    if conflict {
        return Err(invalid());
    }
    Ok(())
}
