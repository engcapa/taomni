//! Desktop-only inspection of local IPC mutations after the transient
//! instance and its proof registry have gone away. Never load receipt_json.
use super::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::now_ms,
};
use rusqlite::params;
use serde::Serialize;

pub(crate) const COMMAND: &str = "orchestration_cli_receipt";

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Receipt {
    request_id: String,
    generation: String,
    state: &'static str,
}

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.cliReceiptUnavailable",
    )
}

pub(crate) fn inspect(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    generation: String,
    request_id: String,
) -> Result<Receipt, OrchestrationError> {
    if window != "main"
        || !service.is_primary_writer()
        || generation != service.generation()
        || request_id.is_empty()
        || request_id.len() > 128
        || request_id.starts_with("--")
        || !request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err(unavailable());
    }
    let store = service.store_guard()?;
    if store.generation() != generation {
        return Err(unavailable());
    }
    // Do not select a preferred subject or command on an ambiguous ID,
    // even when one occurrence is already outside the observation window.
    let rows = store
        .conn
        .prepare(
            "SELECT state,created_at,expires_at FROM idempotency_keys
         WHERE generation=?1 AND request_id=?2 AND principal_id GLOB 'local-ipc:?*' LIMIT 2",
        )
        .and_then(|mut statement| {
            statement
                .query_map(params![generation, request_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|_| unavailable())?;
    drop(store);
    let _authority = service.authority_guard(COMMAND, epoch)?;
    let now = now_ms();
    let state = match rows.as_slice() {
        [(state, created, expires)]
            if *created >= 0
                && *created <= now
                && now < *expires
                && now.saturating_sub(*created) < 86_400_000 =>
        {
            match state.as_str() {
                "committed" => "recorded",
                "in_flight" => "unresolved",
                _ => "unavailable",
            }
        }
        _ => "unavailable",
    };
    Ok(Receipt {
        request_id,
        generation,
        state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn r73_owner_inspects_unique_local_mutation_after_restart_without_releasing_payload() {
        let temp = tempfile::tempdir().unwrap();
        let open = || OrchestrationService::open_persistent(temp.path(), "gen").unwrap();
        let seed = |service: &OrchestrationService,
                    principal: &str,
                    id: &str,
                    created: i64,
                    confirmed: bool| {
            service
                .commit(|s| {
                    s.idempotency_check(principal, "question.ask", id, &json!({}), created)?;
                    if confirmed {
                        s.idempotency_commit(
                            principal,
                            "question.ask",
                            id,
                            "private-id",
                            &json!({"body":"private-body"}),
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
        };
        let old = open();
        seed(&old, "local-ipc:worker", "first", now_ms(), true);
        seed(&old, "local-ipc:worker", "waiting", now_ms(), false);
        seed(
            &old,
            "local-ipc:worker",
            "expired",
            now_ms() - 86_400_000,
            true,
        );
        seed(&old, "desktop:main", "desktop", now_ms(), true);
        let previous = old.instance_id().to_owned();
        drop(old);
        let current = open();
        assert_ne!(previous, current.instance_id());
        let epoch = current.capture_request_epoch(COMMAND).unwrap();
        let check = |id: &str| inspect(&current, "main", epoch, "gen".into(), id.into());
        let receipt = check("first").unwrap();
        assert_eq!(
            serde_json::to_value(receipt).unwrap(),
            json!({"state":"recorded","generation":"gen","requestId":"first"})
        );
        assert_eq!(check("waiting").unwrap().state, "unresolved");
        for id in ["missing", "desktop", "expired"] {
            assert_eq!(check(id).unwrap().state, "unavailable");
        }
        assert!(check("bad id").is_err());
        assert!(inspect(&current, "other", epoch, "gen".into(), "first".into()).is_err());
        assert!(inspect(&current, "main", epoch, "old".into(), "first".into()).is_err());
        seed(&current, "local-ipc:another", "first", now_ms(), true);
        assert_eq!(check("first").unwrap().state, "unavailable");
        current.on_vault_locked(now_ms()).unwrap();
        assert!(check("waiting").is_err());
        current.on_vault_unlocked();
        assert!(check("waiting").is_err());
    }
}
