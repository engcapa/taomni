//! A read-only SSH/SFTP history page must not present an ambiguous
//! intermediate consent as active. The original receipt and second
//! approval are distinct, never an authority to connect or release data.
use super::*;
use crate::orchestration::worker_sessions::{REVISION, SFTP_TEXT, Scope};

const MFA: &str = "mfa.authorize_authentication";
const TEXT: &str = "worker.session.sftp.text.handoff.v1";

fn exactly_bound_phase(
    s: &OrchestrationStore,
    operation: &str,
    policy: &str,
    started: i64,
) -> Result<String> {
    let mut q = s
        .conn
        .prepare(
            "SELECT CASE WHEN actor='desktop:main' AND policy=?2 AND decision='confirmed'
          AND created_at=?3 AND result IN ('reading','awaitingAuthentication','authenticating',
                                            'awaitingText','checkingText') THEN result END
         FROM audit_log WHERE operation_id=?1 LIMIT 2",
        )
        .map_err(|_| denied())?;
    // Count every row for this operation, not just the ones already
    // matching the expected decision, actor or policy.
    let rows = q
        .query_map(params![operation, policy, started], |r| {
            r.get::<_, String>(0)
        })
        .map_err(|_| denied())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| denied())?;
    let [phase] = rows.as_slice() else {
        return Err(denied());
    };
    Ok(phase.clone())
}

fn second_decisions(
    s: &OrchestrationStore,
    operation: &str,
    policy: &str,
    alternate: &str,
    started: i64,
    expires: i64,
    now: i64,
) -> Result<Vec<String>> {
    let mut q = s
        .conn
        .prepare(
            "SELECT CASE WHEN operation_id=?1 AND actor='desktop:main' AND policy=?3
                AND decision IN ('approved','consumed') AND typeof(created_at)='integer'
                AND created_at BETWEEN ?4 AND ?5 AND created_at<?6
                AND typeof(result)='text' AND length(result)=64 AND length(CAST(result AS BLOB))=64
                AND result NOT GLOB '*[^0-9a-f]*' THEN decision END
         FROM audit_log WHERE operation_id IN (?1,?2) LIMIT 2",
        )
        .map_err(|_| denied())?;
    q.query_map(
        params![
            format!("{policy}.{operation}"),
            format!("{alternate}.{operation}"),
            policy,
            started,
            now,
            expires
        ],
        |r| r.get::<_, String>(0),
    )
    .map_err(|_| denied())?
    .collect::<rusqlite::Result<Vec<_>>>()
    .map_err(|_| denied())
}

pub(super) fn reading_phase(
    s: &OrchestrationStore,
    operation: &str,
    action: &str,
    started: i64,
    updated: i64,
    expires: i64,
) -> Result<String> {
    let now = now_ms();
    // This is historical, not proof of an unexpired live lease. But a
    // read cannot assert a phase supported only by future observations or
    // an impossible receipt interval.
    if !(started..=now).contains(&updated)
        || updated >= expires
        || !expires
            .checked_sub(started)
            .is_some_and(|n| (1..=90_000).contains(&n))
    {
        return Err(denied());
    }
    let (scope, policy, alternate) = match action {
        REVISION => (Scope::SshRevision, MFA, TEXT),
        SFTP_TEXT => (Scope::SftpPublicText, TEXT, MFA),
        _ => return Err(denied()),
    };
    let phase = exactly_bound_phase(s, operation, scope.policy(), started)?;
    let second = second_decisions(s, operation, policy, alternate, started, expires, now)?;
    let single = match second.as_slice() {
        [] => None,
        [choice] => Some(choice.as_str()),
        _ => return Err(denied()),
    };
    let valid = match (action, phase.as_str(), single) {
        (REVISION, "reading", None | Some("consumed")) => true,
        (REVISION, "awaitingAuthentication", None) => true,
        (REVISION, "authenticating", Some("approved")) => true,
        (SFTP_TEXT, "reading" | "awaitingText", None) => true,
        (SFTP_TEXT, "checkingText", Some("approved")) => true,
        _ => false,
    };
    if !valid {
        return Err(denied());
    }
    Ok(phase)
}

#[cfg(test)]
#[path = "remote_history_phase_tests.rs"]
mod tests;
