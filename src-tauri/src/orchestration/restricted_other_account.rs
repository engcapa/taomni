//! A provider-wide actor scan precedes admission, when the account may
//! still be unknown. A confirmed exit is attributable to a different
//! member only if each charge has a matching pair and the original common
//! grant or a verified sequence of reductions proves account ownership.
use super::{
    Funding, Identity, OrchestrationStore, Result, billing_admission, billing_identity,
    build_budget_scope_key, hash, reset_required,
};
use rusqlite::{OptionalExtension, params};

pub(in crate::orchestration) fn other_payer(
    s: &OrchestrationStore,
    reviewed: &str,
    reviewed_key: &str,
    run: &str,
    dispatch: &str,
) -> Result<bool> {
    use crate::orchestration::budget_actor_recovery::FENCED_EXIT;
    let Some((raw, at)) = s.conn.query_row(
        &format!("SELECT b.identity_json,b.verified_at_ms
         FROM dispatches d JOIN tasks t ON d.task_id=t.id
         JOIN billing_identities b ON b.dispatch_id=d.id
         JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=d.epoch
         JOIN fenced_dispatch_exits f ON {FENCED_EXIT}
         WHERE d.id=?1 AND t.run_id=?2 AND t.parent_task_id IS NULL
           AND d.agent_id=t.agent_id AND d.slot_held=0 AND d.state='fenced'
           AND d.submission='accepted' AND d.environment_id='local'
           AND p.profile_generation=?3 AND b.profile_generation=?3
           AND b.identity_json=p.identity_json AND length(CAST(b.identity_json AS BLOB))<=4096
           AND p.verified_at_ms BETWEEN 1 AND b.verified_at_ms
           AND b.verified_at_ms BETWEEN d.created_at AND f.confirmed_at_ms
           AND (json_type(t.spec_json,'$.accountScope') IS NULL
                OR json_extract(t.spec_json,'$.accountScope')=json_extract(b.identity_json,'$.account'))
           AND EXISTS(SELECT 1 FROM sessions se WHERE se.dispatch_id=d.id
               AND se.provider=json_extract(b.identity_json,'$.provider')
               AND se.native_session_ref=b.native_session_ref)
           AND NOT EXISTS(SELECT 1 FROM effects e WHERE e.dispatch_id=d.id
               AND e.state IN ('prepared','dispatched','unknown'))"),
        params![dispatch, run, s.generation()],
        |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?)),
    ).optional().map_err(|_|reset_required())? else {return Ok(false)};
    let login: Identity = serde_json::from_str(&raw).map_err(|_| reset_required())?;
    let key = billing_admission::proof_key(&login)?;
    if reviewed_key == key
        || !login.trusted()
        || billing_admission::applies(reviewed, &login.account)
        || serde_json::to_string(&login).map_err(|_| reset_required())? != raw
        || billing_identity::reservation_witness(s, dispatch, &login, at, &key)?.is_none()
    {
        return Ok(false);
    }
    s.check_login_generation(&login)?;
    let run_scope = format!("run:{run}");
    let mut q = s
        .conn
        .prepare(
            "SELECT r.turn_id,r.reset_at_ms,r.limit_nano,r.reserved_nano,r.settled_nano,
             r.state='settled' AND f.amount_nano=r.settled_nano AND f.revision=(
                SELECT max(b.revision) FROM billing_turn_statements b
                WHERE b.dispatch_id=r.dispatch_id AND b.reservation_turn_id=r.turn_id)
         FROM budget_reservations r LEFT JOIN fenced_turn_final_costs f
           ON f.dispatch_id=r.dispatch_id AND f.reservation_turn_id=r.turn_id
         WHERE r.dispatch_id=?1 AND r.scope_key=?2 ORDER BY r.turn_id LIMIT 1025",
        )
        .map_err(|_| reset_required())?;
    let rows = q
        .query_map(params![dispatch, run_scope], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<bool>>(5)?,
            ))
        })
        .map_err(|_| reset_required())?;
    let mut count = 0i64;
    for row in rows {
        let (turn, closing, limit, reserved, settled, verified) =
            row.map_err(|_| reset_required())?;
        count += 1;
        if count > 1024 || verified != Some(true) {
            return Ok(false);
        }
        let (grant, approved) = original(s, &run_scope, closing, &limit)?;
        let Some(payer) = grant.members.iter().find(|m| m.key == key) else {
            return Ok(false);
        };
        if !grant
            .members
            .iter()
            .any(|m| m.key == reviewed_key && m.scope == hash(reviewed))
            && !super::OriginalFunding::verified_departure(
                s,
                &run_scope,
                &grant,
                approved,
                reviewed,
                reviewed_key,
            )?
        {
            return Ok(false);
        }
        let paid = build_budget_scope_key(
            &login.account,
            &login.provider,
            "local",
            run,
            Some(payer.end),
        );
        payer.same(s, &paid)?;
        let pair: bool = s
            .conn
            .query_row(
                "SELECT count(*)=1 AND count(CASE WHEN scope_key=?3 AND state='settled'
               AND limit_nano=?4 AND reset_at_ms=?5 AND reserved_nano=?6 AND settled_nano=?7
               THEN 1 END)=1 FROM budget_reservations
             WHERE dispatch_id=?1 AND turn_id=?2 AND scope_key LIKE 'acct:%'",
                params![
                    dispatch,
                    turn,
                    paid,
                    payer.limit,
                    payer.end,
                    reserved,
                    settled
                ],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())?;
        if !pair {
            return Ok(false);
        }
    }
    // Missing, extra or unresolved rows never become proof by omission.
    let covered:bool = s.conn.query_row(
        "SELECT (SELECT count(*) FROM budget_reservations WHERE dispatch_id=?1
                    AND scope_key LIKE 'acct:%')=?2
            AND (SELECT count(*) FROM fenced_turn_final_costs WHERE dispatch_id=?1)=?2
            AND NOT EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?1 AND state!='settled')",
        params![dispatch,count], |r|r.get(0),
    ).map_err(|_|reset_required())?;
    Ok(count > 0 && covered)
}

fn original(s: &OrchestrationStore, run: &str, end: i64, limit: &str) -> Result<(Funding, i64)> {
    let (encoded,previous,at):(String,i64,i64) = s.conn.query_row(
        "SELECT restricted_funding_json,previous_reset_at_ms,renewed_at_ms FROM budget_cycle_rollovers
         WHERE scope_key=?1 AND next_reset_at_ms=?2 AND restricted_funding_json IS NOT NULL",
        params![run,end],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).map_err(|_|reset_required())?;
    let grant: Funding = serde_json::from_str(&encoded).map_err(|_| reset_required())?;
    let value = limit.parse().map_err(|_| reset_required())?;
    if grant.validate(s, run, previous, end, value, at, None)? != encoded {
        return Err(reset_required());
    }
    grant.verify(s, at)?;
    Ok((grant, at))
}
