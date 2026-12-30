//! One private answer after the desktop broker approved a live SSH challenge.
//! Store::admitted owns the outer transaction. The actor commits usage before
//! any envelope can leave the host, including when the caller later disconnects.
use rusqlite::{Connection, params};
use taomni_mfa_api::ssh_authentication::{Request, WINDOW_MS};
use taomni_mfa_engine::{crypto::DataKey, otp, store};
use zeroize::Zeroizing;

const UNAVAILABLE: &str = "MFA_SSH_UNAVAILABLE";

pub(super) fn answer(
    conn: &Connection,
    key: &DataKey,
    request: Request,
    now_ms: i64,
) -> Result<serde_json::Value, String> {
    // Keep all denials indistinguishable at the RPC boundary.
    issue(conn, key, request, now_ms).ok_or_else(|| UNAVAILABLE.into())
}

fn issue(
    conn: &Connection,
    key: &DataKey,
    request: Request,
    now_ms: i64,
) -> Option<serde_json::Value> {
    if conn.is_autocommit() || !request.valid_at(now_ms) {
        return None;
    }
    let b = &request.binding;
    let id = b.account_id.as_str();
    let start = now_ms - now_ms % WINDOW_MS;
    let sealed = store::get_sealed(conn, id).ok()??;
    let account = &sealed.account;
    if account.issuer != b.issuer
        || account.account_name != b.account_name
        || account.kind != otp::OtpKind::Totp
        || account.digits != 6
        || account.counter != 0
        || account.period != 30
        || account.last_used_at.is_some_and(|at| at < 0 || at >= start)
        || account.created_at <= 0
        || account.updated_at < account.created_at
        || account.updated_at > b.issued_at_ms
    {
        return None;
    }
    // Do not use the compatibility reader's enum fallback for malformed
    // legacy values. Reject an edited or stale row before opening its secret.
    let exact = conn.query_row(
        "SELECT count(*) FROM mfa_accounts WHERE id=?1 AND issuer=?2 AND account_name=?3
         AND kind='totp' AND algorithm=?4 AND use_count BETWEEN 0 AND 9223372036854775806
         AND typeof(use_count)='integer' AND (last_used_at IS NULL OR typeof(last_used_at)='integer')",
        params![id, b.issuer, b.account_name, account.algorithm.as_str()],
        |r| r.get::<_,i64>(0),
    ).ok()?;
    if exact != 1 {
        return None;
    }
    let secret = store::open_secret(key, &sealed).ok()?;
    if secret.len() < 16 {
        return None;
    }
    let code = Zeroizing::new(otp::hotp(
        &secret,
        b.window,
        account.digits,
        account.algorithm,
    ));
    drop(secret);
    let envelope = request.seal(code, now_ms)?;
    let wire = serde_json::to_value(envelope).ok()?;
    if conn
        .execute(
            "UPDATE mfa_accounts SET use_count=use_count+1, last_used_at=?1
         WHERE id=?2 AND updated_at=?3 AND use_count=?4
           AND (last_used_at IS NULL OR last_used_at<?5)",
            params![
                now_ms,
                account.id,
                account.updated_at,
                account.use_count,
                start
            ],
        )
        .ok()?
        != 1
    {
        return None;
    }
    let after = store::get_account(conn, &account.id).ok()??;
    let mut expected = account.clone();
    expected.last_used_at = Some(now_ms);
    expected.use_count = expected.use_count.checked_add(1)?;
    (after == expected).then_some(wire)
}

#[cfg(test)]
#[path = "ssh_authentication_tests.rs"]
mod tests;
