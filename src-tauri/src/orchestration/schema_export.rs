//! JSON Schema draft 2020-12 export for orchestration & capability contracts (§3.2).

use super::contract::{
    AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams, HandshakeRequest,
    HandshakeResponse, OrchestrationError, OrchestrationEvent, OrchestrationRequest,
    OrchestrationResponse, SendMailParams, SubscriptionSnapshot, WorkerDoneParams,
};
use schemars::schema_for;
use serde_json::{Value, json};

pub fn orchestration_v1_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://taomni.dev/contracts/orchestration.v1.schema.json",
        "title": "Taomni Orchestration Contract v1",
        "protocol": "taomni.orchestration.contract.v1",
        "$defs": {
            "OrchestrationRequest": schema_for!(OrchestrationRequest),
            "OrchestrationResponse": schema_for!(OrchestrationResponse),
            "OrchestrationError": schema_for!(OrchestrationError),
            "HandshakeRequest": schema_for!(HandshakeRequest),
            "HandshakeResponse": schema_for!(HandshakeResponse),
            "CreateRunParams": schema_for!(CreateRunParams),
            "CreateTaskParams": schema_for!(CreateTaskParams),
            "WorkerDoneParams": schema_for!(WorkerDoneParams),
            "AskQuestionParams": schema_for!(AskQuestionParams),
            "AnswerQuestionParams": schema_for!(AnswerQuestionParams),
            "SendMailParams": schema_for!(SendMailParams),
            "OrchestrationEvent": schema_for!(OrchestrationEvent),
            "SubscriptionSnapshot": schema_for!(SubscriptionSnapshot)
        }
    })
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
