//! Portable & cross-domain context handoff with field allowlist, UTF-8 byte budget, and pending intent (T3 / §6.3, §7 / TASK-18, 20c).

use super::contract::{ErrorCode, OrchestrationError};
use super::policy::SensitivityLabel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HandoffDeliveryState {
    Pending,
    Injected,
    Inline,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HandoffItem {
    pub item_id: String,
    pub kind: String,
    pub label: SensitivityLabel,
    pub content: String,
    pub priority: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OmittedRange {
    pub item_id: String,
    pub reason: String,
    pub original_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreparedHandoff {
    pub handoff_id: String,
    pub source_revision: u64,
    pub target_thread: String,
    pub selected_items: Vec<HandoffItem>,
    pub omitted_ranges: Vec<OmittedRange>,
    pub total_bytes: usize,
    pub budget_bytes: usize,
    pub delivery_state: HandoffDeliveryState,
}

/// Filter items by destination sensitivity allowlist FIRST, then pack within UTF-8 byte budget (T3).
/// Raw reasoning, credentials, and disallowed items are never included.
pub fn prepare_handoff(
    handoff_id: impl Into<String>,
    source_revision: u64,
    target_thread: impl Into<String>,
    items: &[HandoffItem],
    max_allowed_label: SensitivityLabel,
    budget_bytes: usize,
) -> PreparedHandoff {
    let mut permitted = Vec::new();
    let mut omitted_ranges = Vec::new();
    for item in items {
        if item.kind == "raw_reasoning"
            || item.kind == "credential"
            || item.label > max_allowed_label
        {
            omitted_ranges.push(OmittedRange {
                item_id: item.item_id.clone(),
                reason: "policy_filtered".into(),
                original_bytes: item.content.len(),
            });
        } else {
            permitted.push(item.clone());
        }
    }
    // Higher priority first (e.g. task objective & approved decisions before recent messages).
    permitted.sort_by(|a, b| b.priority.cmp(&a.priority));
    let mut selected_items = Vec::new();
    let mut total_bytes = 0usize;
    for item in permitted {
        let bytes = item.content.len();
        if total_bytes + bytes <= budget_bytes {
            total_bytes += bytes;
            selected_items.push(item);
        } else {
            omitted_ranges.push(OmittedRange {
                item_id: item.item_id,
                reason: "budget_exceeded".into(),
                original_bytes: bytes,
            });
        }
    }
    PreparedHandoff {
        handoff_id: handoff_id.into(),
        source_revision,
        target_thread: target_thread.into(),
        selected_items,
        omitted_ranges,
        total_bytes,
        budget_bytes,
        delivery_state: HandoffDeliveryState::Pending,
    }
}

/// Guard against duplicate or inline fallback while native delivery is `Pending` (T3).
pub fn begin_native_delivery(
    current: HandoffDeliveryState,
) -> Result<HandoffDeliveryState, OrchestrationError> {
    match current {
        HandoffDeliveryState::Pending => Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.handoffDeliveryPending",
        )),
        HandoffDeliveryState::Injected | HandoffDeliveryState::Inline => {
            Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffAlreadyDelivered",
            ))
        }
        HandoffDeliveryState::Rejected => Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.handoffRejected",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_filters_sensitive_first_then_respects_utf8_budget() {
        let items = vec![
            HandoffItem {
                item_id: "i-cred".into(),
                kind: "credential".into(),
                label: SensitivityLabel::Restricted,
                content: "Bearer secret".into(),
                priority: 10,
            },
            HandoffItem {
                item_id: "i-summary".into(),
                kind: "summary".into(),
                label: SensitivityLabel::Public,
                content: "异常集中在重试阶段".into(), // 27 UTF-8 bytes
                priority: 9,
            },
            HandoffItem {
                item_id: "i-extra".into(),
                kind: "message".into(),
                label: SensitivityLabel::Public,
                content: "🚀 extra detail that exceeds the small byte budget".into(),
                priority: 5,
            },
        ];
        let prepared = prepare_handoff(
            "ho-1",
            3,
            "codex-thread-2",
            &items,
            SensitivityLabel::Internal,
            32,
        );
        assert_eq!(prepared.selected_items.len(), 1);
        assert_eq!(prepared.selected_items[0].item_id, "i-summary");
        assert_eq!(prepared.omitted_ranges.len(), 2);
        assert_eq!(prepared.delivery_state, HandoffDeliveryState::Pending);
        // Re-attempting while Pending returns EffectUnknown (no silent inline fallback).
        assert_eq!(
            begin_native_delivery(prepared.delivery_state)
                .unwrap_err()
                .code,
            ErrorCode::EffectUnknown
        );
    }
}
