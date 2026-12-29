//! Require both the accepted native thread and the turn recorded when
//! the provider accepted. Calls cannot migrate between wakes.
use super::*;

pub(super) fn accepted(
    store: &OrchestrationStore,
    c: &ClaimedDispatch,
    provider: &str,
    thread: &str,
    turn: &str,
) -> Result<String> {
    if turn.is_empty()
        || turn.trim() != turn
        || turn.len() > 512
        || turn.chars().any(char::is_control)
    {
        return Err(stale());
    }
    let local = if c.epoch == 1 {
        "turn-1".to_owned()
    } else {
        format!("resume-{}", c.epoch)
    };
    store.conn.query_row(
        "SELECT json_array(a.context_generation, l.reservation_turn_id, l.native_turn_id,
              l.created_at_ms,q.created_at_ms,
              (SELECT json_array(p.profile_generation,p.identity_json,p.verified_at_ms)
               FROM dispatch_billing_pins p WHERE p.dispatch_id=a.dispatch_id AND p.epoch=?2),
              (SELECT json_array(b.profile_generation,b.identity_json,b.native_session_ref,b.verified_at_ms)
               FROM billing_identities b WHERE b.dispatch_id=a.dispatch_id),
              (SELECT value_json FROM settings WHERE key='provider.slot.v1.'||a.dispatch_id))
         FROM sessions a JOIN reservation_turn_links l ON l.dispatch_id=a.dispatch_id
           AND l.reservation_turn_id=?4 AND l.native_turn_id=?5
         JOIN reservation_request_links q ON q.dispatch_id=a.dispatch_id
           AND q.reservation_turn_id=?4 AND q.native_turn_id=?5
           AND q.local_turn_id=?5 AND q.provider_request_id=''
         WHERE a.id='sess-'||?1 AND a.dispatch_id=?1 AND a.provider=?6
           AND a.native_session_ref=?3 AND a.context_generation=?2 AND a.submission='accepted'
           AND a.foreground_state='running' AND a.liveness='live'
           AND NOT EXISTS(SELECT 1 FROM reservation_request_links x
               WHERE x.dispatch_id=?1 AND x.native_turn_id!=''
                 AND ((x.reservation_turn_id=?4 AND x.native_turn_id!=?5)
                   OR (x.reservation_turn_id!=?4 AND x.native_turn_id=?5)))
           AND NOT EXISTS(SELECT 1 FROM reservation_turn_links x
               WHERE x.dispatch_id=?1 AND x.native_turn_id=?5 AND x.reservation_turn_id!=?4)",
        params![c.dispatch_id,c.epoch,thread,local,turn,provider],|row|row.get(0)
    ).map_err(|_|stale())
}
