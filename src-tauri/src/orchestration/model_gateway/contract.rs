//! A billing authority signs an allowlist, never a destination selected by
//! the worker. No secret or worker-provided header is part of this document.
use super::{Result, denied};
use axum::http::{HeaderMap, Method, Uri};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

#[path = "program_identity.rs"]
mod program_identity;
pub(in crate::orchestration) use program_identity::{
    fingerprint, fingerprint_matching, fingerprint_while, same_program,
};

pub(super) const MAX_INPUT: usize = 512 * 1024;
pub(super) const MAX_RESPONSE: u64 = 8 * 1024 * 1024;
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
enum Protocol {
    #[serde(rename = "taomni.messages.v1")]
    Messages,
    #[serde(rename = "taomni.responses.v1")]
    Responses,
    #[serde(rename = "taomni.responses.json.v1")]
    ResponsesJson,
    #[serde(rename = "taomni.gemini.generate.v1")]
    Gemini,
    #[serde(rename = "taomni.gemini.stream.v1")]
    GeminiStream,
    #[serde(rename = "taomni.gemini.dialog.v1")]
    GeminiDialog,
    #[serde(rename = "taomni.gemini.dialog.stream.v1")]
    GeminiDialogStream,
    #[serde(rename = "taomni.deepseek.chat.v1")]
    DeepSeek,
    #[serde(rename = "taomni.deepseek.chat.stream.v1")]
    DeepSeekStream,
}
const MAX_TOOL_COUNT: usize = 128;

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Manifest {
    protocol: Protocol,
    pub(super) model: String,
    pub(super) max_output_tokens: u64,
    pub(super) max_requests: u32,
    cli_sha256: String,
    pub(super) worker_sha256: String,
    key_sha256: String,
    all_in_request_nano_usd: Option<String>,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn hash_ok(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Manifest {
    pub(crate) fn parse(provider: &str, bytes: &[u8]) -> Result<Self> {
        let value: Self = serde_json::from_slice(bytes).map_err(|_| denied())?;
        let prefix = match value.protocol {
            Protocol::Messages => "claude-",
            Protocol::DeepSeek | Protocol::DeepSeekStream => "deepseek-",
            Protocol::Responses | Protocol::ResponsesJson => "gpt-",
            Protocol::Gemini
            | Protocol::GeminiStream
            | Protocol::GeminiDialog
            | Protocol::GeminiDialogStream => "gemini-",
        };
        if provider != value.provider()
            || (value.deepseek() && !super::deepseek::model(&value.model))
            || (value.buffered() && (value.max_requests != 1 || value.max_output_tokens > 8192))
            || ((value.dialog() || value.buffered() || value.deepseek())
                && !value
                    .all_in_request_nano_usd
                    .as_deref()
                    .is_some_and(|price| {
                        price.len() <= 18
                            && !price.starts_with('0')
                            && !price.is_empty()
                            && price.bytes().all(|b| b.is_ascii_digit())
                    }))
            || (value.owner_turn()
                && (value.max_requests != 1
                    || value.max_output_tokens > 8192
                    || value.cli_sha256 != value.worker_sha256
                    || value.model.contains("..")
                    || !value
                        .model
                        .as_bytes()
                        .last()
                        .is_some_and(u8::is_ascii_alphanumeric)))
            || !value.model.starts_with(prefix)
            || !(prefix.len() + 1..=96).contains(&value.model.len())
            || !value
                .model
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
            || !(1..=65536).contains(&value.max_output_tokens)
            || !(1..=16).contains(&value.max_requests)
            || ![&value.cli_sha256, &value.worker_sha256, &value.key_sha256]
                .iter()
                .all(|s| hash_ok(s))
        {
            return Err(denied());
        }
        Ok(value)
    }

    pub(super) fn gemini(&self) -> bool {
        matches!(
            self.protocol,
            Protocol::Gemini
                | Protocol::GeminiStream
                | Protocol::GeminiDialog
                | Protocol::GeminiDialogStream
        )
    }

    pub(super) fn deepseek(&self) -> bool {
        matches!(self.protocol, Protocol::DeepSeek | Protocol::DeepSeekStream)
    }

    pub(super) fn deepseek_stream(&self) -> bool {
        self.protocol == Protocol::DeepSeekStream
    }

    pub(super) fn owner_stream(&self) -> bool {
        self.gemini_stream() || self.deepseek_stream()
    }

    pub(super) fn owner_turn(&self) -> bool {
        self.gemini() || self.deepseek()
    }

    pub(super) fn dialog(&self) -> bool {
        matches!(
            self.protocol,
            Protocol::GeminiDialog | Protocol::GeminiDialogStream
        )
    }

    pub(super) fn gemini_stream(&self) -> bool {
        matches!(
            self.protocol,
            Protocol::GeminiStream | Protocol::GeminiDialogStream
        )
    }

    pub(super) fn responses(&self) -> bool {
        matches!(self.protocol, Protocol::Responses | Protocol::ResponsesJson)
    }

    pub(super) fn buffered(&self) -> bool {
        self.protocol == Protocol::ResponsesJson
    }

    pub(super) fn provider(&self) -> &'static str {
        match self.protocol {
            Protocol::Messages => "claude-code",
            Protocol::DeepSeek | Protocol::DeepSeekStream => "deepseek",
            Protocol::Responses | Protocol::ResponsesJson => "codex",
            Protocol::Gemini
            | Protocol::GeminiStream
            | Protocol::GeminiDialog
            | Protocol::GeminiDialogStream => "google-gemini",
        }
    }

    pub(super) fn agent(&self) -> &'static str {
        match self.protocol {
            Protocol::Messages => "Claude Code",
            Protocol::DeepSeek | Protocol::DeepSeekStream => "DeepSeek API",
            Protocol::Responses | Protocol::ResponsesJson => "Codex",
            Protocol::Gemini
            | Protocol::GeminiStream
            | Protocol::GeminiDialog
            | Protocol::GeminiDialogStream => "ACP · Gemini",
        }
    }

    pub(super) fn endpoint(&self) -> String {
        match self.protocol {
            Protocol::Messages => "https://api.anthropic.com/v1/messages".into(),
            Protocol::DeepSeek | Protocol::DeepSeekStream => super::deepseek::ENDPOINT.into(),
            Protocol::Responses | Protocol::ResponsesJson => {
                "https://api.openai.com/v1/responses".into()
            }
            Protocol::GeminiStream | Protocol::GeminiDialogStream => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
                self.model
            ),
            Protocol::Gemini | Protocol::GeminiDialog => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                self.model
            ),
        }
    }

    pub(super) fn destination(&self) -> &'static str {
        match self.protocol {
            Protocol::Messages => "model:anthropic",
            Protocol::DeepSeek | Protocol::DeepSeekStream => "model:deepseek",
            Protocol::Responses | Protocol::ResponsesJson => "model:openai",
            Protocol::Gemini
            | Protocol::GeminiStream
            | Protocol::GeminiDialog
            | Protocol::GeminiDialogStream => "model:google-gemini",
        }
    }

    // Rotation changes only the bound key. A replacement model, executable,
    // protocol or cost policy requires an independent account selection.
    pub(in crate::orchestration) fn rotation_scope(&self) -> String {
        digest(
            serde_json::json!([
                if self.deepseek_stream() {
                    "taomni.model.deepseek-chat-stream-rotation.v1"
                } else if self.deepseek() {
                    "taomni.model.deepseek-chat-rotation.v1"
                } else if self.buffered() {
                    "taomni.model.responses-json-rotation.v1"
                } else if self.dialog() {
                    "taomni.model.dialog-rotation.v1"
                } else {
                    "taomni.model.rotation.v1"
                },
                self.endpoint(),
                self.model,
                self.cli_sha256,
                self.worker_sha256,
                self.max_output_tokens,
                self.max_requests,
                self.all_in_request_nano_usd
            ])
            .to_string()
            .as_bytes(),
        )
    }

    pub(in crate::orchestration) fn ceiling(
        &self,
        identity: &crate::orchestration::billing_identity::Identity,
    ) -> Result<Option<crate::orchestration::billing_ceiling::Ceiling>> {
        if self.provider() != identity.provider {
            return Err(denied());
        }
        self.all_in_request_nano_usd
            .as_deref()
            .map(|price| {
                crate::orchestration::billing_ceiling::Ceiling::from_proof(
                    identity,
                    price,
                    self.max_requests,
                )
            })
            .transpose()
    }

    pub(super) fn matches_executables(&self, cli: &Path, worker: &Path) -> Result<()> {
        if (self.owner_turn() && cli != worker)
            || fingerprint(cli)? != self.cli_sha256
            || fingerprint(worker)? != self.worker_sha256
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn accepts_key(&self, s: &str) -> bool {
        (16..=512).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_graphic())
            && digest(s.as_bytes()) == self.key_sha256
    }
}

pub(super) struct Projection {
    pub body: String,
    pub beta: Option<String>,
    pub stream: bool,
    pub local_session: Option<String>,
}

// Deliberately narrow. Hosted tools such as web search, file references,
// remote MCP, URL content, storage, connectors and responses referencing
// other conversations all need separate, currently unavailable permissions.
fn supported_content(value: &Value, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    if value.is_string() {
        return true;
    }
    value.as_array().is_some_and(|blocks| {
        blocks.len() <= 1024
            && blocks.iter().all(|block| match block["type"].as_str() {
                Some("text") => block["text"].is_string() && block.get("citations").is_none(),
                Some("tool_use") => block["name"].is_string() && block["input"].is_object(),
                Some("tool_result") => supported_content(&block["content"], depth + 1),
                _ => false,
            })
    })
}

fn safe_text(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !s.chars()
        .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\0'))
        && ![
            "-----begin ",
            "sk-ant-",
            "sk-proj-",
            "ghp_",
            "github_pat_",
            "xoxb-",
            "bearer eyj",
        ]
        .iter()
        .any(|prefix| lower.contains(prefix))
        && !lower
            .split("lease-")
            .skip(1)
            .any(|v| v.bytes().take_while(u8::is_ascii_hexdigit).count() >= 32)
}

pub(super) fn safe_fields(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().all(|(k, v)| safe_text(k) && safe_fields(v)),
        Value::Array(items) => items.iter().all(safe_fields),
        Value::String(s) => safe_text(s),
        _ => true,
    }
}

pub(super) fn project(
    manifest: &Manifest,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    bytes: &[u8],
) -> Result<Projection> {
    if method != Method::POST
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || headers.get_all("content-type").iter().count() != 1
        || headers.contains_key("content-encoding")
        || headers.contains_key("upgrade")
        || !headers
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| s.split(';').next() == Some("application/json"))
        || bytes.is_empty()
        || bytes.len() > MAX_INPUT
    {
        return Err(denied());
    }
    if manifest.owner_turn() {
        let path = if manifest.deepseek() {
            super::deepseek::LOCAL
        } else {
            "/v1/taomni/gemini"
        };
        if uri.path_and_query().map(|p| p.as_str()) != Some(path)
            || headers.get_all("host").iter().count() != 1
            || headers.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "host" | "connection" | "content-type" | "content-length"
                )
            })
            || headers.get("host").and_then(|v| v.to_str().ok()) != Some("localhost")
        {
            return Err(denied());
        }
        return super::gemini::project(manifest, bytes);
    }
    if manifest.responses() {
        if uri.path() != "/v1/responses"
            || uri.query().is_some()
            || headers.contains_key("anthropic-version")
            || headers.contains_key("anthropic-beta")
        {
            return Err(denied());
        }
        return super::responses::project(manifest, bytes);
    }
    if uri.path() != "/v1/messages"
        || !matches!(uri.query(), None | Some("beta=true"))
        || headers
            .get("anthropic-version")
            .and_then(|h| h.to_str().ok())
            != Some("2023-06-01")
    {
        return Err(denied());
    }
    let beta = headers
        .get("anthropic-beta")
        .map(|h| h.to_str().map(str::to_owned).map_err(|_| denied()))
        .transpose()?;
    if headers.get_all("anthropic-beta").iter().count() > 1
        || beta.as_ref().is_some_and(|v| {
            v.is_empty()
                || v.len() > 1024
                || !v
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b',' | b'.' | b'-' | b' '))
                || !safe_text(v)
        })
    {
        return Err(denied());
    }
    let mut body: Value = serde_json::from_slice(bytes).map_err(|_| denied())?;
    let map = body.as_object_mut().ok_or_else(denied)?;
    // Never relay a worker's user ID, local path or session metadata by default.
    map.remove("metadata");
    if !map.keys().all(|s| {
        matches!(
            s.as_str(),
            "messages"
                | "model"
                | "max_tokens"
                | "system"
                | "stream"
                | "temperature"
                | "top_p"
                | "top_k"
                | "stop_sequences"
                | "tools"
                | "tool_choice"
                | "thinking"
                | "output_config"
                | "cache_control"
        )
    }) || body["model"] != manifest.model
        || body.get("stream").is_some_and(|v| !v.is_boolean())
        || body["max_tokens"]
            .as_u64()
            .is_none_or(|n| n == 0 || n > manifest.max_output_tokens)
        || body.get("system").is_some_and(|s| !supported_content(s, 0))
        || body.get("tools").is_some_and(|t| {
            t.as_array().is_none_or(|tools| {
                tools.len() > MAX_TOOL_COUNT
                    || tools.iter().any(|tool| {
                        !tool["name"].is_string()
                            || !tool["input_schema"].is_object()
                            || tool.get("type").is_some_and(|t| t != "custom")
                    })
            })
        })
        || body["messages"].as_array().is_none_or(|msgs| {
            msgs.is_empty()
                || msgs.len() > 1024
                || msgs.iter().any(|m| {
                    !matches!(m["role"].as_str(), Some("assistant" | "user"))
                        || !supported_content(&m["content"], 0)
                })
        })
        || !safe_fields(&body)
    {
        return Err(denied());
    }
    let stream = body["stream"] == true;
    // Serialize exactly the projected document the person will see. Duplicate
    // input keys and untrusted headers can never change what the API receives.
    let body = body.to_string();
    if body.len() > MAX_INPUT {
        return Err(denied());
    }
    Ok(Projection {
        body,
        beta,
        stream,
        local_session: None,
    })
}
