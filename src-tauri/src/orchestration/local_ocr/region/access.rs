use super::*;
use crate::orchestration::{
    contract::AuthenticatedPrincipal, domain_auth::dispatch_has_public_code_egress,
};

fn summary(action: &str) -> String {
    json!({"action":action,"desktopOnly":true,"egress":"no_llm_body"}).to_string()
}

fn exact(s: &OrchestrationStore, id: &str, action: &str) -> Result<()> {
    let ok: bool = s
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main'
         AND policy='personal.region' AND decision='authorized' AND result=?2 THEN 1 END)=1
         FROM audit_log WHERE operation_id=?1",
            rusqlite::params![id, summary(action)],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !ok {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn record(
    s: &OrchestrationStore,
    ticket: &Ticket,
    action: &str,
    epoch: u64,
    expires: i64,
) -> Result<()> {
    if s.conn.is_autocommit() || !ticket.ready() {
        return Err(denied());
    }
    let id = match action {
        CAPTURE if ticket.digest.get().is_none() => &ticket.capture_operation,
        ACTION if ticket.digest.get().is_some() => {
            exact(s, &ticket.capture_operation, CAPTURE)?;
            &ticket.ocr_operation
        }
        _ => return Err(denied()),
    };
    let now = now_ms();
    let person = AuthenticatedPrincipal::desktop_human("main", now);
    let grant = GrantScope {
        actions: [action.to_owned()].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        worktree_root: None,
        vault_epoch: epoch,
        expires_at_ms: expires,
    };
    if dispatch_has_public_code_egress(s, &person, &grant)? {
        return Err(denied());
    }
    authorize_domain_action(
        s,
        &grant,
        action,
        &[SensitivityLabel::Confidential],
        "local:desktop",
        None,
        epoch,
        now,
    )?;
    // Operation ids are unrelated to the review token. Audit the decision
    // only, without a shared event, private coordinates or a digest.
    let count = s
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'desktop:main','personal.region','authorized',?2,?3
         WHERE NOT EXISTS (SELECT 1 FROM audit_log WHERE operation_id=?1)",
            rusqlite::params![id, summary(action), now],
        )
        .map_err(|_| denied())?;
    if count != 1 {
        return Err(denied());
    }
    exact(s, id, action)
}
