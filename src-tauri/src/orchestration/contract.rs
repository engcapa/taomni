//! Wire protocol types for `taomni.orchestration.contract.v1`.
//! Cross-process fields use camelCase; 64-bit sequences and exact amounts serialize as decimal strings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ORCHESTRATION_PROTOCOL_V1: &str = "taomni.orchestration.contract.v1";
fn empty_params() -> Value {
    serde_json::json!({})
}

pub const CAPABILITY_PROTOCOL_V1: &str = "taomni.capability.contract.v1";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrchestrationRequest {
    pub protocol: String,
    pub request_id: String,
    pub command: String,
    #[serde(default = "empty_params")]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationResponse {
    pub ok: bool,
    pub request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OrchestrationError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl OrchestrationResponse {
    pub fn success(
        request_id: impl Into<String>,
        seq: u64,
        result: Value,
        next: Option<&str>,
    ) -> Self {
        Self {
            ok: true,
            request_id: request_id.into(),
            seq: Some(seq.to_string()),
            result: Some(result),
            error: None,
            next: next.map(ToOwned::to_owned),
        }
    }

    pub fn failure(
        request_id: impl Into<String>,
        error: OrchestrationError,
        next: Option<&str>,
    ) -> Self {
        Self {
            ok: false,
            request_id: request_id.into(),
            seq: None,
            result: None,
            error: Some(error),
            next: next.map(ToOwned::to_owned),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationError {
    pub code: ErrorCode,
    pub retryable: bool,
    pub message_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl OrchestrationError {
    pub fn new(code: ErrorCode, retryable: bool, message_key: impl Into<String>) -> Self {
        Self {
            code,
            retryable,
            message_key: message_key.into(),
            details: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn exit_code(&self) -> i32 {
        match self.code {
            ErrorCode::InvalidInput | ErrorCode::IdempotencyParamMismatch => 2,
            ErrorCode::Unauthorized
            | ErrorCode::ScopeDenied
            | ErrorCode::HumanRequired
            | ErrorCode::VaultLocked
            | ErrorCode::OutputBlocked => 3,
            ErrorCode::Conflict
            | ErrorCode::RunBusy
            | ErrorCode::DagCycle
            | ErrorCode::TaskNotReady
            | ErrorCode::DispatchFenced
            | ErrorCode::StaleRevision
            | ErrorCode::Expired
            | ErrorCode::OwnerChanged
            | ErrorCode::PreviewStale
            | ErrorCode::AnchorOutdated => 4,
            ErrorCode::RuntimeUnavailable
            | ErrorCode::StoreBusy
            | ErrorCode::ResyncRequired
            | ErrorCode::ProfileChanged
            | ErrorCode::ToolUnavailable
            | ErrorCode::NotFound
            | ErrorCode::InteractiveRequired => 5,
            ErrorCode::EffectUnknown => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidInput,
    Unauthorized,
    NotFound,
    RunBusy,
    DagCycle,
    ScopeDenied,
    TaskNotReady,
    DispatchFenced,
    EffectUnknown,
    StaleRevision,
    IdempotencyParamMismatch,
    Conflict,
    Expired,
    OwnerChanged,
    PreviewStale,
    HumanRequired,
    AnchorOutdated,
    ResyncRequired,
    ProfileChanged,
    VaultLocked,
    InteractiveRequired,
    ToolUnavailable,
    OutputBlocked,
    StoreBusy,
    RuntimeUnavailable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalRole {
    Human,
    Coordinator,
    Worker,
    Mobile,
    ExternalMcp,
    ImBot,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticatedPrincipal {
    pub subject: String,
    pub role: PrincipalRole,
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u64>,
    pub audience: String,
    pub authenticated_at_ms: i64,
}

impl AuthenticatedPrincipal {
    pub fn desktop_human(window_label: impl Into<String>, now_ms: i64) -> Self {
        Self {
            subject: "desktop-human".to_string(),
            role: PrincipalRole::Human,
            channel: format!("desktop:{}", window_label.into()),
            device_id: Some("local-desktop".to_string()),
            run_id: None,
            dispatch_id: None,
            epoch: None,
            audience: "taomni.orchestration.desktop".to_string(),
            authenticated_at_ms: now_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HandshakeRequest {
    pub protocol: String,
    pub capabilities: Vec<String>,
    pub generation: String,
    pub instance_id: String,
    #[serde(default)]
    pub lease_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeResponse {
    pub ok: bool,
    pub protocol: String,
    pub generation: String,
    pub instance_id: String,
    pub capabilities: Vec<String>,
    pub writer_role: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Active,
    Frozen,
    Settled,
    Archived,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Pending,
    Ready,
    Running,
    WaitingInput,
    BlockedDependency,
    Completed,
    Failed,
    CircuitBroken,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DispatchState {
    Starting,
    Active,
    Stopping,
    Settled,
    Fenced,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SubmissionState {
    Prepared,
    SentUnobserved,
    Accepted,
    ConfirmedNotSent,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOutcome {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateRunParams {
    pub project_id: String,
    pub base_ref: String,
    pub objective: String,
    pub lead_agent: String,
    #[serde(default)]
    pub policy_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTaskParams {
    pub run_id: String,
    pub title: String,
    pub agent_id: String,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub spec: Value,
    #[serde(default)]
    pub requested_scope: Vec<String>,
    #[serde(default)]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerDoneParams {
    pub task_id: String,
    pub dispatch_id: String,
    pub revision: String,
    pub outcome: WorkerOutcome,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AskQuestionParams {
    pub dispatch_id: String,
    pub question_id: Option<String>,
    pub body: String,
    #[serde(default)]
    pub allowed_responders: Vec<String>,
    #[serde(default)]
    pub deadline_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerQuestionParams {
    pub question_id: String,
    pub dispatch_id: String,
    pub revision: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendMailParams {
    pub run_id: String,
    pub mailbox_id: String,
    pub recipients: Vec<String>,
    pub message_type: String,
    pub body: String,
    #[serde(default)]
    pub reply_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AckMailParams {
    pub mailbox_id: String,
    pub delivery_id: String,
    pub consumer_generation: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationEvent {
    pub seq: String,
    pub generation: String,
    pub run_id: Option<String>,
    pub entity_id: String,
    pub revision: String,
    pub event_type: String,
    pub projection: Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSnapshot {
    pub subscription_id: String,
    pub window_label: String,
    pub annotations: Value,
    pub capabilities: Vec<String>,
    pub generation: String,
    pub watermark_seq: String,
    pub runs: Value,
    pub tasks: Value,
    pub approvals: Value,
    pub questions: Value,
    pub settings: Value,
}
