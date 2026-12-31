use super::{
    AccountInvoice, Envelope, Identity, Key, OrchestrationStore, Result, Value, billing_identity,
    hash, invalid, json, now_ms, params,
};
use crate::orchestration::{billing_admission, budget_store::parse_nano, supervisor_actors};
use rusqlite::OptionalExtension;

pub(super) fn original(
    s: &OrchestrationStore,
    key: &Key,
    selected: &Identity,
    issued: i64,
) -> Result<(Identity, bool)> {
    let (raw, agent, epoch): (String, String, i64) = s
        .conn
        .query_row(
            "SELECT p.identity_json,d.agent_id,p.epoch FROM dispatch_billing_pins p
         JOIN dispatches d ON d.id=p.dispatch_id AND d.environment_id='local'
         WHERE p.dispatch_id=?1 AND p.profile_generation=?2 ORDER BY p.epoch LIMIT 1",
            params![key.dispatch, s.generation()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| invalid())?;
    let identity: Identity = serde_json::from_str(&raw).map_err(|_| invalid())?;
    // An ordinary ACP task can share this display name. Only the original
    // approved API plan can attribute its single turn to a Google login.
    let matches_provider = if let Some(expected) =
        crate::orchestration::provider_label::owner_agent(&identity.provider)
    {
        agent == expected
            && epoch == 1
            && key.turn == "turn-1"
            && s.reviewed_owner_model(&identity.provider, None, Some(&key.dispatch))?
    } else {
        supervisor_actors::resolve_provider_model(&agent, None)
            .is_ok_and(|m| m.provider_instance == identity.provider)
    };
    if identity.provider != selected.provider
        || identity.issuer != selected.issuer
        || identity.account != selected.account
        || !identity.trusted()
        || !matches_provider
        || billing_identity::reservation_witness(
            s,
            &key.dispatch,
            &identity,
            issued,
            &billing_admission::proof_key(&identity)?,
        )?
        .is_none()
    {
        return Err(invalid());
    }
    // A dispatch may already have a reservation but no attached provider
    // session. Once either record appears both must match the exact pin.
    let (session, bound): (bool, bool) = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE dispatch_id=?1),
          EXISTS(SELECT 1 FROM billing_identities WHERE dispatch_id=?1)",
            [&key.dispatch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| invalid())?;
    if session || bound {
        let one = s
            .conn
            .query_row(
                "SELECT COUNT(*)=1 AND SUM(CASE WHEN i.profile_generation=?2 AND i.identity_json=?3
               AND v.provider=?4 AND i.verified_at_ms BETWEEN 0 AND ?5
               AND v.native_session_ref=i.native_session_ref AND length(i.native_session_ref)>0
               THEN 1 ELSE 0 END)=1
             FROM sessions v JOIN billing_identities i ON i.dispatch_id=v.dispatch_id
             WHERE v.dispatch_id=?1 HAVING COUNT(*)>0",
                params![key.dispatch, s.generation(), raw, identity.provider, issued],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .map_err(|_| invalid())?;
        if one != Some(true) {
            return Err(invalid());
        }
    }
    Ok((identity, bound))
}

// The usage store's account label does not authorize a dispatch. Count
// only records that agree with this exact session and resolve to one
// reservation through a native turn, a local turn or a request link.
pub(super) fn usage_links() -> String {
    let disputed = OrchestrationStore::disputed_usage_sql();
    format!(
        "WITH records AS (
           SELECT u.record_key,NULLIF(u.turn_id,'') AS tid,NULLIF(u.request_id,'') AS rid,
             NOT ({disputed}) AND EXISTS(SELECT 1 FROM sessions v WHERE v.dispatch_id=u.dispatch_id
               AND v.provider=u.provider_instance AND v.native_session_ref=u.session_id
               AND v.profile_ref=u.account_scope) AS aligned
           FROM usage_records u WHERE u.dispatch_id=?1),
         links AS (
           SELECT u.record_key,l.reservation_turn_id AS turn FROM records u
             JOIN reservation_request_links l ON l.dispatch_id=?1 AND
               (u.tid=l.local_turn_id OR u.tid=l.native_turn_id OR u.rid=l.provider_request_id)
           UNION
           SELECT u.record_key,l.reservation_turn_id FROM records u
             JOIN reservation_turn_links l ON l.dispatch_id=?1 AND
               (u.tid=l.native_turn_id OR u.rid=l.native_request_id)
           UNION
           SELECT u.record_key,r.turn_id FROM records u
             JOIN budget_reservations r ON r.dispatch_id=?1 AND u.tid=r.turn_id),
         resolved AS (
           SELECT u.record_key, CASE WHEN u.aligned AND count(l.turn)=1 AND
             EXISTS(SELECT 1 FROM budget_reservations r WHERE r.dispatch_id=?1 AND r.turn_id=l.turn)
             THEN min(l.turn) END AS turn
           FROM records u LEFT JOIN links l ON l.record_key=u.record_key GROUP BY u.record_key)"
    )
}

pub(super) fn usage(s: &OrchestrationStore, key: &Key) -> Result<(i64, bool)> {
    s.conn.query_row(
        &format!("{} SELECT COUNT(*) FILTER(WHERE turn=?2), COUNT(*) FILTER(WHERE turn IS NULL)>0 FROM resolved", usage_links()),
        params![key.dispatch,key.turn], |r| Ok((r.get(0)?,r.get(1)?))
    ).map_err(|_|invalid())
}

#[derive(Default)]
struct Position {
    scopes: u32,
    held: u32,
    pending: bool,
    unknown: bool,
    released: bool,
    max_hold: Option<u128>,
    settled: Option<u128>,
}

impl Position {
    fn read(s: &OrchestrationStore, key: &Key) -> Result<Self> {
        let mut stmt = s
            .conn
            .prepare(
                "SELECT state,reserved_nano,settled_nano FROM budget_reservations
             WHERE dispatch_id=?1 AND turn_id=?2 ORDER BY scope_key",
            )
            .map_err(|_| invalid())?;
        let rows = stmt
            .query_map(params![key.dispatch, key.turn], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|_| invalid())?;
        let mut result = Self::default();
        for row in rows {
            let (state, reserved, settled) = row.map_err(|_| invalid())?;
            let held = parse_nano(&reserved)?;
            let actual = settled.as_deref().map(parse_nano).transpose()?;
            result.scopes = result.scopes.checked_add(1).ok_or_else(invalid)?;
            match (state.as_str(), actual) {
                ("reserved" | "unknown", None) => {
                    result.held += 1;
                    result.pending |= state == "reserved";
                    result.unknown |= state == "unknown";
                    result.max_hold = Some(result.max_hold.unwrap_or(0).max(held));
                }
                ("released", Some(0)) => result.released = true,
                ("settled", Some(n)) if result.settled.is_none_or(|old| old == n) => {
                    result.settled = Some(n)
                }
                _ => return Err(invalid()),
            }
        }
        if result.scopes == 0 {
            return Err(invalid());
        }
        Ok(result)
    }

    fn status(&self) -> &'static str {
        if self.held == self.scopes && self.pending && !self.unknown {
            "reserved"
        } else if self.held == self.scopes && self.unknown && !self.pending {
            "unknown"
        } else if self.held == 0 && self.settled.is_some() && !self.released {
            "settled"
        } else if self.held == 0 && self.settled.is_none() && self.released {
            "released"
        } else {
            "mixed"
        }
    }
}

pub(super) fn project(
    s: &OrchestrationStore,
    key: &Key,
    selected: &Identity,
    raw: Option<Envelope>,
    invoice: Option<AccountInvoice>,
) -> Result<Value> {
    let now = now_ms();
    let issued = invoice.as_ref().map_or(now, |item| item.issued());
    let (identity, bound) = original(s, key, selected, issued)?;
    let position = Position::read(s, key)?;
    let (records, unassigned) = usage(s, key)?;
    let charge = match (raw, invoice) {
        (None, None) => Value::Null,
        (Some(envelope), Some(bill)) => {
            let fact = bill.project(
                s,
                &identity,
                &key.dispatch,
                &key.turn,
                envelope.revision,
                envelope.received,
                now,
            )?;
            if !bound
                || position
                    .settled
                    .is_some_and(|v| fact["budgetNano"] != v.to_string())
            {
                return Err(invalid());
            }
            fact
        }
        _ => return Err(invalid()),
    };
    let alias = hash(&json!([
        s.generation(),
        identity.provider,
        identity.issuer,
        identity.instance
    ]));
    let turn = hash(&json!([
        "taomni.provider.turn.v1",
        s.generation(),
        key.dispatch,
        key.turn
    ]));
    let status = position.status();
    let mut item = json!({
        "turnRef":turn, "credentialGeneration":identity.generation.to_string(),
        "instanceAlias":&alias[..16], "sameCredential":&identity==selected, "bound":bound,
        "records":records, "unassignedOnDispatch":unassigned,
        "scopes":position.scopes,"heldScopes":position.held,"status":status,
        "maxHoldNano":position.max_hold.map(|n|n.to_string()),
        "settledNano":position.settled.filter(|_|status=="settled").map(|n|n.to_string()),
        "invoice":charge
    });
    let basis = if bound && records > 0 {
        super::gateway::Basis::ConfirmedLogs
    } else if bound
        && records == 0
        && !unassigned
        && item["invoice"].is_null()
        && matches!(status, "reserved" | "unknown")
    {
        super::gateway::Basis::Unlogged { now }
    } else {
        super::gateway::Basis::CountsOnly
    };
    if let Some(usage) = super::gateway::read(s, key, &identity, basis)? {
        item["gatewayUsage"] = usage.view;
    }
    Ok(item)
}
