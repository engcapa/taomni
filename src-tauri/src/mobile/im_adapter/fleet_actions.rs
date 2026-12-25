//! Trusted IM adapter orchestration handlers (`fleet` dispatch & `fleet-approve` ordinary
//! approval) extracted from `actions.rs` to keep module size within bounds (R4-12).

use super::actions::{Reply, Request};
use crate::mobile::Core;

pub(super) fn execute_fleet_action(
    core: &Core,
    action: &str,
    target: &str,
    rest: &str,
    request: Option<&Request>,
) -> Result<Reply, String> {
    let Some(req_ctx) = request else {
        return Err("im_identity_missing".into());
    };
    let principal = crate::orchestration::contract::AuthenticatedPrincipal::desktop_human(
        "im-adapter",
        crate::orchestration::store::now_ms(),
    );

    if action == "fleet-approve" || (action == "fleet" && target.eq_ignore_ascii_case("approve")) {
        let all_args = if action == "fleet-approve" {
            if rest.is_empty() {
                target.to_string()
            } else {
                format!("{target} {rest}")
            }
        } else {
            rest.to_string()
        };
        let tokens: Vec<&str> = all_args.split_whitespace().collect();
        if tokens.len() < 5 {
            return Err(
                "usage: fleet-approve <approvalId> <rev> <ownerLabel> <previewHash> allow|deny"
                    .into(),
            );
        }
        let revision = tokens[1]
            .parse::<i64>()
            .map_err(|_| "invalid_approval_revision".to_string())?;
        let decision = match tokens[4].to_ascii_lowercase().as_str() {
            "allow" | "approve" => "allow",
            "deny" | "reject" => "deny",
            _ => return Err("decision must be allow or deny".into()),
        };
        let resp = core.state().core.orchestration.execute(
            &principal,
            crate::orchestration::contract::OrchestrationRequest {
                protocol: crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: format!("feishu-appr-{}", req_ctx.key),
                command: "im.ingest".into(),
                params: serde_json::json!({
                    "platform": "feishu",
                    "channelId": req_ctx.chat,
                    "messageId": req_ctx.key,
                    "senderId": req_ctx.open_id,
                    "actionKind": "approve",
                    "approvalId": tokens[0],
                    "expectedRevision": revision,
                    "expectedOwnerLabel": tokens[2],
                    "previewHash": tokens[3],
                    "decision": decision
                }),
            },
        );
        if !resp.ok {
            return Err(resp
                .error
                .map(|e| e.message_key)
                .unwrap_or_else(|| "im_fleet_approval_denied".into()));
        }
        return Ok(Reply::Text(format!(
            "已完成普通审批 {}（{}）。",
            tokens[0], decision
        )));
    }

    if target.is_empty() {
        return Err("usage: fleet <template> [summary]".into());
    }
    let resp = core.state().core.orchestration.execute(
        &principal,
        crate::orchestration::contract::OrchestrationRequest {
            protocol: crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: format!("feishu-{}", req_ctx.key),
            command: "im.ingest".into(),
            params: serde_json::json!({
                "platform": "feishu",
                "channelId": req_ctx.chat,
                "messageId": req_ctx.key,
                "senderId": req_ctx.open_id,
                "actionKind": "dispatch",
                "templateId": target,
                "summary": rest
            }),
        },
    );
    if !resp.ok {
        return Err(resp
            .error
            .map(|e| e.message_key)
            .unwrap_or_else(|| "im_fleet_denied".into()));
    }
    let run_id = resp
        .result
        .as_ref()
        .and_then(|v| v["runId"].as_str())
        .unwrap_or("unknown");
    Ok(Reply::Text(format!(
        "已创建 Fleet 计划预览 Run {run_id}（需桌面端显式批准后执行）。"
    )))
}
