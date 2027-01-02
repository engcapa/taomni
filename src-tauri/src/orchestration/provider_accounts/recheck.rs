//! A reviewed, revocable exception for a single new model approval after
//! an unknown limit. This decision neither contacts a provider nor sends
//! a model request. It cannot override an explicit waiting period.
use super::*;
use crate::orchestration::model_gateway::limits::Scope;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Decision {
    slot_ref: String,
    review: String,
    confirmed: bool,
    allow: bool,
}

pub(super) fn decide(
    owner: &OrchestrationService,
    store: &OrchestrationStore,
    epoch: u64,
    request: &Request,
    decision: &Decision,
) -> Result<Value> {
    if !decision.confirmed || decision.slot_ref.len() != 64 || decision.review.len() != 64 {
        return Err(invalid());
    }
    let issued = std::time::Instant::now();
    let now = now_ms();
    let before = inventory(owner, store, epoch, request, now)?;
    if before.response["review"] != decision.review {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    let (index, (_, entry)) = before
        .choices
        .iter()
        .enumerate()
        .find(|(_, (slot, _))| slot == &decision.slot_ref)
        .ok_or_else(invalid)?;
    let row = &before.response["items"][index];
    let expected = if decision.allow { "review" } else { "armed" };
    if row["active"] != true || row["limit"]["phase"] != expected {
        return Err(invalid());
    }
    Scope::new(&entry.login)?.decide_at(store, owner, decision.allow, now, issued)?;
    let mut after = inventory(owner, store, epoch, request, now_ms())?.response;
    let updated = &after["items"][index];
    if updated["slotRef"] != decision.slot_ref
        || updated["active"] != true
        || updated["limit"]["revision"] == row["limit"]["revision"]
        || updated["limit"]["phase"] != if decision.allow { "armed" } else { "review" }
    {
        return Err(invalid());
    }
    after["recheckReceipt"] =
        json!({"slotRef":decision.slot_ref,"review":decision.review,"allow":decision.allow});
    Ok(after)
}
