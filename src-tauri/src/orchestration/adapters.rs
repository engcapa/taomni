//! Unified provider adapter events, Codex 3-way RPC framing, ACP v1/v2 negotiation, PTY OSC parser, and 42-agent catalog (§5, O5, O9 / TASK-09, 10, 20a).

use super::contract::{ErrorCode, OrchestrationError};
use super::policy::CapabilityLevel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LivenessState {
    Live,
    ExitedRecoverable,
    ExitedReclaimed,
    Unverifiable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResumeOutcome {
    Resumed,
    ContextMissing,
    Incompatible,
    AuthenticationRequired,
    Ambiguous,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AdapterEventEnvelope {
    pub attempt_epoch: u64,
    pub context_generation: u64,
    pub session_ref: String,
    pub turn_ref: Option<String>,
    pub source_seq: u64,
    pub event: AdapterEvent,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcpActivity {
    pub reported: bool,
    pub terminals: u32,
    pub tool_calls: u32,
    pub subagents: u32,
    pub other: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AdapterEvent {
    Initialized {
        provider: String,
        version: String,
    },
    PromptAccepted {
        turn_id: String,
    },
    ForegroundRunning,
    RequiresAction {
        request_id: Value,
        tool_name: String,
        offered_options: Vec<String>,
    },
    ClaudeRequestCleared {
        request_id: String,
        item_id: String,
    },
    CodexRequestCleared {
        request_id: String,
        item_id: String,
    },
    AcpBackground {
        activity: Option<AcpActivity>,
    },
    ToolProgress {
        summary: String,
    },
    UsageObserved {
        input: u64,
        cache_read: u64,
        cache_write: u64,
        output: u64,
        reasoning: u64,
        model: Option<String>,
        provider_request_id: Option<String>,
        provider_message_id: Option<String>,
        native_turn_id: Option<String>,
    },
    ForegroundEnded {
        stop_reason: String,
    },
    Disconnected {
        reason: String,
    },
    ProcessExited {
        code: Option<i32>,
    },
}

/// Three-way JSON-RPC classifier for Codex app-server (§5.1 / TASK-09b).
/// Preserves both string and numeric request IDs so server requests are never dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexRpcFrame {
    Response {
        id: Value,
        result: Option<Value>,
        error: Option<Value>,
    },
    ServerRequest {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
}

pub fn classify_codex_rpc_frame(frame: &Value) -> Result<CodexRpcFrame, OrchestrationError> {
    if frame
        .get("id")
        .is_some_and(|id| !id.is_null() && !id.is_string() && !id.is_i64() && !id.is_u64())
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.malformedRpcFrame",
        ));
    }
    let has_id = frame.get("id").is_some_and(|v| !v.is_null());
    let method = frame.get("method").and_then(Value::as_str);
    match (has_id, method) {
        (true, Some(m)) => Ok(CodexRpcFrame::ServerRequest {
            id: frame["id"].clone(),
            method: m.to_string(),
            params: frame.get("params").cloned().unwrap_or(Value::Null),
        }),
        (false, Some(m)) => Ok(CodexRpcFrame::Notification {
            method: m.to_string(),
            params: frame.get("params").cloned().unwrap_or(Value::Null),
        }),
        (true, None) => Ok(CodexRpcFrame::Response {
            id: frame["id"].clone(),
            result: frame.get("result").cloned(),
            error: frame.get("error").cloned(),
        }),
        (false, None) => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.malformedRpcFrame",
        )),
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AcpProtocolVersion {
    V1,
    V2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AcpNegotiatedCapabilities {
    pub version: AcpProtocolVersion,
    pub load_session: bool,
    pub session_resume_v2: bool,
    pub resume_strategy: String,
}

/// Negotiate ACP v1 vs v2 without allowing unverified v2 to masquerade as v1 (§5.1 / TASK-10).
pub fn negotiate_acp_capabilities(
    requested: AcpProtocolVersion,
    reported_version: u32,
    supports_load_session: bool,
    supports_v2_resume: bool,
) -> Result<AcpNegotiatedCapabilities, OrchestrationError> {
    match (requested, reported_version) {
        (AcpProtocolVersion::V1, 1) => Ok(AcpNegotiatedCapabilities {
            version: AcpProtocolVersion::V1,
            load_session: supports_load_session,
            session_resume_v2: false,
            resume_strategy: if supports_load_session {
                "load_session".into()
            } else {
                "resident_only".into()
            },
        }),
        (AcpProtocolVersion::V2, 2) => Ok(AcpNegotiatedCapabilities {
            version: AcpProtocolVersion::V2,
            load_session: false,
            session_resume_v2: supports_v2_resume,
            resume_strategy: if supports_v2_resume {
                "v2_resume_replay".into()
            } else {
                "resident_only".into()
            },
        }),
        _ => Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.acpVersionMismatch",
        )),
    }
}

/// Validate ACP permission selection: must be offered and never auto-pick `allow_always` (§5.1).
pub fn validate_acp_permission_choice(
    offered_option_ids: &[String],
    chosen_id: &str,
    user_explicitly_chose_always: bool,
) -> Result<(), OrchestrationError> {
    if !offered_option_ids.iter().any(|id| id == chosen_id) {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.acpOptionNotOffered",
        ));
    }
    if chosen_id.contains("allow_always") && !user_explicitly_chose_always {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.acpAutoAllowAlwaysDenied",
        ));
    }
    Ok(())
}

/// Incremental OSC parser for PTY agent status hints (O9). Bounded buffer; UI hint only.
pub struct IncrementalOscParser {
    buf: String,
    in_osc: bool,
    max_len: usize,
}

impl IncrementalOscParser {
    pub fn new(max_len: usize) -> Self {
        Self {
            buf: String::new(),
            in_osc: false,
            max_len: max_len.clamp(64, 4096),
        }
    }

    /// Feed a chunk; returns `(clean_terminal_text, parsed_osc_payloads)`.
    pub fn feed(&mut self, chunk: &str) -> (String, Vec<String>) {
        let mut plain = String::new();
        let mut frames = Vec::new();
        let mut chars = chunk.chars().peekable();
        while let Some(c) = chars.next() {
            if !self.in_osc {
                if c == '\x1b' && chars.peek() == Some(&']') {
                    chars.next();
                    self.in_osc = true;
                    self.buf.clear();
                } else {
                    plain.push(c);
                }
            } else if c == '\x07' {
                frames.push(std::mem::take(&mut self.buf));
                self.in_osc = false;
            } else if c == '\x1b' && chars.peek() == Some(&'\\') {
                chars.next();
                frames.push(std::mem::take(&mut self.buf));
                self.in_osc = false;
            } else if self.buf.len() >= self.max_len {
                // Malformed/unterminated OSC: flush as plain text and reset.
                plain.push_str(&std::mem::take(&mut self.buf));
                plain.push(c);
                self.in_osc = false;
            } else {
                self.buf.push(c);
            }
        }
        (plain, frames)
    }
}

/// Protocol implementation and executable readiness are deliberately distinct.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentExecutionBoundary {
    ManagedPrerequisites,
    LocalInspection,
    NotDispatchable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentCatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub tier: &'static str,
    pub transport: &'static str,
    pub support: CapabilityLevel,
    pub execution_boundary: AgentExecutionBoundary,
}

/// Curated 42-agent catalog with explicit support level declarations (O9 / AC-18).
pub fn agent_catalog() -> Vec<AgentCatalogEntry> {
    let core = [
        (
            "claude-code",
            "Claude Code",
            "tier1",
            "stream_json",
            CapabilityLevel::Supported,
        ),
        (
            "codex",
            "Codex",
            "tier1",
            "json_rpc",
            CapabilityLevel::Supported,
        ),
        (
            "acp-gemini",
            "ACP · Gemini",
            "tier1",
            "acp_v1",
            CapabilityLevel::Supported,
        ),
        (
            "acp-v2-preview",
            "ACP v2 Preview",
            "tier2",
            "acp_v2",
            CapabilityLevel::Unverified,
        ),
        (
            "builtin-llm",
            "Taomni Built-in",
            "tier1",
            "builtin",
            CapabilityLevel::Supported,
        ),
    ];
    let mut entries: Vec<AgentCatalogEntry> = core
        .into_iter()
        .map(|(id, name, tier, transport, support)| AgentCatalogEntry {
            id,
            name,
            tier,
            transport,
            support,
            execution_boundary: if transport == "builtin" {
                AgentExecutionBoundary::LocalInspection
            } else if support == CapabilityLevel::Supported {
                AgentExecutionBoundary::ManagedPrerequisites
            } else {
                AgentExecutionBoundary::NotDispatchable
            },
        })
        .collect();
    let extended: [(&str, &str); 37] = [
        ("aider", "Aider"),
        ("amp", "Amp"),
        ("augment", "Augment"),
        ("cline", "Cline"),
        ("continue", "Continue"),
        ("copilot-cli", "GitHub Copilot CLI"),
        ("cody", "Sourcegraph Cody"),
        ("cursor-agent", "Cursor Agent"),
        ("devin-cli", "Devin CLI"),
        ("droid", "Factory Droid"),
        ("goose", "Goose"),
        ("junie", "Junie"),
        ("kilo-code", "Kilo Code"),
        ("kiro", "Kiro"),
        ("mentat", "Mentat"),
        ("opencode", "OpenCode"),
        ("openhands", "OpenHands"),
        ("plandex", "Plandex"),
        ("q-cli", "Amazon Q CLI"),
        ("qwen-code", "Qwen Code"),
        ("roo-code", "Roo Code"),
        ("sweep", "Sweep"),
        ("swe-agent", "SWE-agent"),
        ("tabby-agent", "Tabby Agent"),
        ("trae", "Trae"),
        ("windsurf-cli", "Windsurf CLI"),
        ("zed-agent", "Zed Agent"),
        ("mistral-vibe", "Mistral Vibe"),
        ("deepseek-coder", "DeepSeek CLI"),
        ("kimi-cli", "Kimi CLI"),
        ("glm-code", "GLM Code"),
        ("minimax-agent", "MiniMax Agent"),
        ("doubao-code", "Doubao Code"),
        ("tongyi-lingma", "Tongyi Lingma"),
        ("baidu-comate", "Comate"),
        ("tencent-codebuddy", "CodeBuddy"),
        ("custom-pty", "Custom PTY Agent"),
    ];
    for (id, name) in extended {
        entries.push(AgentCatalogEntry {
            id,
            name,
            tier: "tier3",
            transport: "pty",
            support: CapabilityLevel::Unverified,
            execution_boundary: AgentExecutionBoundary::NotDispatchable,
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_rpc_preserves_string_and_numeric_request_ids() {
        let req_num = classify_codex_rpc_frame(
            &json!({"id": 42, "method": "item/commandExecution/requestApproval", "params": {}}),
        )
        .unwrap();
        assert!(matches!(req_num, CodexRpcFrame::ServerRequest { id, .. } if id == json!(42)));
        let req_str = classify_codex_rpc_frame(
            &json!({"id": "req-9", "method": "item/fileChange/requestApproval", "params": {}}),
        )
        .unwrap();
        assert!(matches!(req_str, CodexRpcFrame::ServerRequest { id, .. } if id == json!("req-9")));
        let notif = classify_codex_rpc_frame(
            &json!({"method": "turn/completed", "params": {"status": "completed"}}),
        )
        .unwrap();
        assert!(matches!(notif, CodexRpcFrame::Notification { .. }));
    }

    #[test]
    fn acp_v1_v2_split_and_osc_incremental_parser_and_catalog_42() {
        assert_eq!(
            negotiate_acp_capabilities(AcpProtocolVersion::V1, 2, true, true)
                .unwrap_err()
                .code,
            ErrorCode::Conflict
        );
        let v1 = negotiate_acp_capabilities(AcpProtocolVersion::V1, 1, false, false).unwrap();
        assert_eq!(v1.resume_strategy, "resident_only");
        assert_eq!(
            validate_acp_permission_choice(
                &["allow_once".into(), "allow_always".into()],
                "allow_always",
                false
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );

        let mut osc = IncrementalOscParser::new(128);
        let (t1, f1) = osc.feed("hello \x1b]99;state=");
        assert_eq!(t1, "hello ");
        assert!(f1.is_empty());
        let (t2, f2) = osc.feed("working\x07 world");
        assert_eq!(t2, " world");
        assert_eq!(f2, vec!["99;state=working"]);

        let entries = agent_catalog();
        assert_eq!(entries.len(), 42);
        let unique = entries
            .iter()
            .map(|entry| entry.id)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(unique.len(), 42);
        assert_eq!(
            entries
                .iter()
                .filter(|a| a.execution_boundary == AgentExecutionBoundary::ManagedPrerequisites)
                .count(),
            3
        );
        assert_eq!(
            entries
                .iter()
                .filter(|a| a.execution_boundary == AgentExecutionBoundary::LocalInspection)
                .count(),
            1
        );
        assert_eq!(
            entries
                .iter()
                .filter(|a| a.execution_boundary == AgentExecutionBoundary::NotDispatchable)
                .count(),
            38
        );

        let implemented = entries
            .iter()
            .filter(|entry| entry.support == CapabilityLevel::Supported)
            .map(|entry| entry.id)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            implemented,
            std::collections::HashSet::from(["claude-code", "codex", "acp-gemini", "builtin-llm"])
        );
        for entry in entries
            .iter()
            .filter(|entry| entry.support == CapabilityLevel::Unverified)
        {
            assert!(
                super::super::supervisor_actors::resolve_provider_model(entry.id, None).is_err(),
                "{}",
                entry.id
            );
            assert!(
                super::super::supervisor_actors::resolve_provider_model(entry.name, None).is_err(),
                "{}",
                entry.name
            );
        }
    }
}
