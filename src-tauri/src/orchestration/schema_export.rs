//! JSON Schema draft 2020-12 export for orchestration & capability contracts (§3.2).

use super::contract::{
    AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams, HandshakeRequest,
    HandshakeResponse, OrchestrationError, OrchestrationEvent, OrchestrationRequest,
    OrchestrationResponse, SubscriptionSnapshot, WorkerDoneParams,
};
use schemars::SchemaGenerator;
use serde_json::{Value, json};

/// Wire commands. Per-platform availability and caller authority further restrict this list.
pub const COMMANDS: &[&str] = &[
    "run.plan",
    "run.approve",
    "run.create",
    "run.list",
    "run.archive",
    "run.retention",
    "task.create",
    "task.list",
    "task.progress",
    "local.inspect",
    "worker.done",
    "worker.stop",
    "worker.abandon",
    "worker.retry",
    "mail.send",
    "mail.check",
    "mail.ack",
    "question.ask",
    "question.answer",
    "gate.create",
    "gate.resolve",
    "approval.decide",
    "approval.transfer",
    "effect.reconcile",
    "review.annotate",
    "review.send",
    "review.resolve",
    "review.discard",
    "review.diff",
    "review.viewed",
    "usage.summary",
    "usage.scan",
    "usage.scan_cancel",
    "usage.pricing_refresh",
    "usage.billing_import",
    "handoff.prepare",
    "handoff.omitted",
    "handoff.confirm",
    "handoff.ack",
    "checkpoint.capture",
    "checkpoint.restore",
    "race.create",
    "race.select",
    "pr.preview",
    "pr.delivery",
    "handover.decide",
    "pr.watch",
    "trigger.list",
    "trigger.register",
    "trigger.fire",
    "budget.status",
    "budget.set",
    "domain.probe",
    "domain.execute",
    "events.since",
    "settings.get",
    "settings.update",
    "remote.settings_get",
    "remote.settings_update",
    "ssh.env_register",
    "ssh.env_list",
    "ssh.exec_start",
    "ssh.exec_renew",
    "ssh.exec_disconnect",
    "ssh.exec_reconcile",
    "im.policy_set",
    "im.policy_list",
    "im.ingest",
    "mcp.grant_create",
    "mcp.grant_revoke",
    "mcp.grant_list",
    "mcp.server_status",
    "agent.catalog",
    "platform.probe",
];

pub fn orchestration_v1_schema() -> Value {
    let mut generator = SchemaGenerator::default();
    macro_rules! register {
        ($($ty:ty),*) => { $(let _ = generator.subschema_for::<$ty>();)* };
    }
    register!(
        OrchestrationResponse,
        OrchestrationError,
        HandshakeRequest,
        HandshakeResponse,
        CreateRunParams,
        CreateTaskParams,
        WorkerDoneParams,
        AskQuestionParams,
        AnswerQuestionParams,
        super::contract::AckMailParams,
        OrchestrationEvent,
        SubscriptionSnapshot
    );
    let mut root =
        serde_json::to_value(generator.into_root_schema_for::<OrchestrationRequest>()).unwrap();
    let protocol = super::contract::ORCHESTRATION_PROTOCOL_V1;
    root["$id"] = json!("https://taomni.dev/contracts/orchestration.v1.schema.json");
    root["title"] = json!("Taomni Orchestration Contract v1");
    root["protocol"] = json!(protocol);
    let props = &mut root["properties"];
    props["protocol"] = json!({"const":protocol});
    props["requestId"] = json!({"type":"string","minLength":1,"maxLength":256,"pattern":"\\S"});
    props["params"] = json!({"type":"object","default":{}});
    props["command"] = json!({"type":"string","enum":COMMANDS});
    root
}

#[test]
fn checked_contracts_match_exporter() {
    for (schema, file) in [
        (
            orchestration_v1_schema(),
            include_str!("../../../contracts/orchestration.v1.schema.json"),
        ),
        (
            capability_v1_schema(),
            include_str!("../../../contracts/capability.v1.schema.json"),
        ),
    ] {
        assert_eq!(schema, serde_json::from_str::<Value>(file).unwrap());
    }
}

pub fn capability_v1_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://taomni.dev/contracts/capability.v1.schema.json",
        "title": "Taomni Capability Contract v1",
        "protocol": "taomni.capability.contract.v1",
        "type": "object",
        "additionalProperties": false,
        "required": ["tool", "args", "operationId"],
        "properties": {
            "tool": { "type": "string", "minLength": 1 },
            "args": { "type": "object" },
            "operationId": { "type": "string", "minLength": 1 },
            "dryRun": { "type": "boolean", "default": false }
        }
    })
}
