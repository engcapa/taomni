//! A settings dialog may outlive any number of scheduler events. Pin the
//! setting itself, the writer and the Vault epoch instead of a global cursor.
use super::{
    AuthenticatedPrincipal, DispatchHostContext, ErrorCode, OrchestrationError, OrchestrationStore,
    PrincipalRole, Value, json,
};
use crate::orchestration::scheduler::{store_err, store_msg_err};

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::StaleRevision, false, "orch.error.staleRevision")
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidSlots")
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn slot_review(
        &self,
        writer: &str,
        epoch: u64,
    ) -> Result<Value, OrchestrationError> {
        let (slots, revision): (i64, i64) = self
            .conn
            .query_row(
                "SELECT COALESCE(s.value_json, '3'), COALESCE(s.updated_at, 0)
             FROM (SELECT 1) LEFT JOIN settings s ON s.key='max_concurrent_slots'",
                [],
                |row| {
                    let value: String = row.get(0)?;
                    let count = serde_json::from_str::<i64>(&value)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?;
                    Ok((count, row.get(1)?))
                },
            )
            .map_err(|e| store_err("read slot setting", e))?;
        if !(1..=16).contains(&slots)
            || self.max_concurrent_slots() != slots as usize
            || revision < 0
        {
            return Err(stale());
        }
        Ok(json!({
            "generation": self.generation(), "writer":writer,
            "vaultEpoch":epoch.to_string(), "revision":revision.to_string(),
            "maxConcurrentSlots": slots,
        }))
    }
}

fn require_main(actor: &AuthenticatedPrincipal) -> Result<(), OrchestrationError> {
    if actor != &AuthenticatedPrincipal::desktop_human("main", actor.authenticated_at_ms) {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.roleDenied",
        ));
    }
    Ok(())
}

// A replay may acknowledge only the original write while it is still current.
// Do not let an older receipt reset a settings panel after a second update.
pub(super) fn replay(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    params: &Value,
    host: &DispatchHostContext,
    receipt: &Value,
) -> Result<(), OrchestrationError> {
    if params.get("expected").is_none() {
        return Ok(());
    }
    require_main(actor)?;
    let current = store.slot_review(&host.instance_id, host.vault_epoch)?;
    if receipt["slotReview"] != current
        || receipt["maxConcurrentSlots"] != current["maxConcurrentSlots"]
        || receipt["maxConcurrentSlots"] != params["maxConcurrentSlots"]
    {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn update(
    store: &mut OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    params: &Value,
    host: &DispatchHostContext,
    now: i64,
) -> Result<(u64, Value), OrchestrationError> {
    if actor.role != PrincipalRole::Human {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.humanRequired",
        ));
    }
    let requested = params["maxConcurrentSlots"].as_u64().ok_or_else(invalid)?;
    let expected = params.get("expected");
    if let Some(expected) = expected {
        require_main(actor)?;
        if params.as_object().map(|obj| obj.len()) != Some(2) || !(1..=16).contains(&requested) {
            return Err(invalid());
        }
        if *expected != store.slot_review(&host.instance_id, host.vault_epoch)? {
            return Err(stale());
        }
    } else if params.as_object().map(|obj| obj.len()) != Some(1) {
        // A misspelled precondition must never turn into an unconditional write.
        return Err(invalid());
    }
    // Legacy single-field requests retain the old clamping and receipt.
    let applied = store
        .save_max_concurrent_slots(requested.min(16) as usize)
        .map_err(|e| store_err("save slot limit", e))?;
    let mut result = json!({"maxConcurrentSlots":applied});
    let seq = store
        .append_event(None, "settings", 1, "settings.updated", &result, now)
        .map_err(|e| store_msg_err(&e))?;
    if expected.is_some() {
        result["slotReview"] = store.slot_review(&host.instance_id, host.vault_epoch)?;
    }
    Ok((seq, result))
}

#[cfg(test)]
#[path = "slot_settings_tests.rs"]
mod tests;
