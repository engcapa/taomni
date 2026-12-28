//! Shared private lease and active reservation checks for supervised effects.
use super::{
    contract::{ErrorCode, OrchestrationError},
    provider_private,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde_json::json;
use sha2::Digest;
use std::{
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, OrchestrationError>;
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.modelRequestDenied",
    )
}

pub(super) fn lease_token(lease: &Path) -> Result<Zeroizing<String>> {
    provider_private::private_directory(lease.parent().ok_or_else(denied)?)?;
    provider_private::private_file(lease)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(lease)
        .map_err(|_| denied())?;
    let m = file.metadata().map_err(|_| denied())?;
    if !m.is_file()
        || m.len() > 128
        || m.mode() & 0o077 != 0
        || m.uid() != unsafe { libc::geteuid() }
        || m.nlink() != 1
    {
        return Err(denied());
    }
    let mut value = Zeroizing::new(String::new());
    file.take(129)
        .read_to_string(&mut value)
        .map_err(|_| denied())?;
    if value.len() > 128 {
        return Err(denied());
    }
    Ok(value)
}

pub(super) fn budget(
    store: &OrchestrationStore,
    dispatch: &str,
    turn: &str,
    now: i64,
    required: Option<u128>,
) -> Result<String> {
    let mut query = store
        .conn
        .prepare(
            "SELECT b.scope_key,b.state,b.reserved_nano,b.reset_at_ms,p.reset_at_ms,p.limit_nano
         FROM budget_reservations b LEFT JOIN budget_reservations p
           ON p.scope_key=b.scope_key AND p.state='policy'
         WHERE b.dispatch_id=?1 AND b.turn_id=?2 ORDER BY b.scope_key",
        )
        .map_err(|e| store_err("inspect model reservation", e))?;
    let mut rows = query.query(params![dispatch, turn]).map_err(|_| denied())?;
    let mut bound = Vec::new();
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let scope: String = row.get(0).map_err(|_| denied())?;
        let state: String = row.get(1).map_err(|_| denied())?;
        let amount: String = row.get(2).map_err(|_| denied())?;
        let reset: Option<i64> = row.get(3).map_err(|_| denied())?;
        let policy_reset: Option<i64> = row.get(4).map_err(|_| denied())?;
        let limit: String = row.get(5).map_err(|_| denied())?;
        let status = store.query_budget_status(&scope)?;
        let number = |s: &str| s.parse::<u128>().map_err(|_| denied());
        if state != "reserved"
            || reset != policy_reset
            || reset.is_some_and(|n| n <= now)
            || status.previous_period_unresolved
            || number(&amount)? < required.unwrap_or(1)
            || number(&status.total_committed_nano)? > number(&limit)?
        {
            return Err(denied());
        }
        bound.push(json!([scope, amount, reset, limit]));
    }
    if required.is_some() && bound.is_empty() {
        return Err(denied());
    }
    Ok(hex::encode(sha2::Sha256::digest(
        json!(bound).to_string().as_bytes(),
    )))
}
