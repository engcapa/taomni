//! Bounded subset of ACP v1. The peer never receives an account, project,
//! user prompt, command, requested URL, permission answer or client identifier.
use super::program::{Pin, RELEASE};
use crate::orchestration::{
    actor_io::{LineRead, read_bounded_line, write_guarded_decision},
    adapters::{AcpProtocolVersion, negotiate_acp_capabilities},
    json_fields,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use tokio::io::{AsyncBufRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

const MAX_LINE: usize = 64 * 1024;
const MAX_NOTIFICATIONS: usize = 8;
type Checked<T> = std::result::Result<T, Stage>;

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Stage {
    ProgramChanged,
    IsolationFailed,
    LaunchFailed,
    Cancelled,
    TimedOut,
    ProtocolMismatch,
    IdentityMismatch,
    SessionDenied,
    AuthenticationRequired,
    Opened,
    ExitFailed,
    ExitUnconfirmed,
}

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    NotRequested,
    NotOffered,
    AlreadyPlan,
    Acknowledged,
    Confirmed,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Observation {
    pub stage: Stage,
    pub load: Option<bool>,
    pub mode: Option<Mode>,
}
impl Observation {
    pub(super) fn failure(stage: Stage) -> Self {
        Self {
            stage,
            load: None,
            mode: None,
        }
    }
}

fn id(value: &Value) -> Checked<&str> {
    value
        .as_str()
        .filter(|s| {
            (1..=128).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        })
        .ok_or(Stage::ProtocolMismatch)
}

fn shape(val: &Value, required: &[&str], optional: &[&str]) -> bool {
    val.as_object().is_some_and(|obj| {
        required.iter().all(|k| obj.contains_key(*k))
            && obj
                .keys()
                .all(|k| required.contains(&k.as_str()) || optional.contains(&k.as_str()))
    })
}

fn hello(pin: &Pin, value: &Value) -> Checked<bool> {
    let Some(info) = value.get("agentInfo").filter(|v| v.is_object()) else {
        return Err(Stage::IdentityMismatch);
    };
    if info["name"].as_str() != Some(pin.agent_name.as_str()) || info["version"] != RELEASE {
        return Err(Stage::IdentityMismatch);
    }
    let version = value["protocolVersion"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Stage::ProtocolMismatch)?;
    let capabilities = value.get("agentCapabilities");
    if capabilities.is_some_and(|v| !v.is_object())
        || value.get("authMethods").is_some_and(|v| {
            v.as_array().is_none_or(|a| {
                a.len() > 64
                    || a.iter()
                        .any(|m| !m.is_object() || !m["id"].is_string() || !m["name"].is_string())
            })
        })
    {
        return Err(Stage::ProtocolMismatch);
    }
    let load = match capabilities.and_then(|v| v.get("loadSession")) {
        None => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err(Stage::ProtocolMismatch),
    };
    let agreed = negotiate_acp_capabilities(AcpProtocolVersion::V1, version, load, false)
        .map_err(|_| Stage::ProtocolMismatch)?;
    Ok(agreed.load_session)
}

// None means that the reviewed session offered a single, unambiguous
// switch to plan. Never guess the mode from the label or a config option.
fn mode(value: &Value, check: bool) -> Checked<Option<Mode>> {
    if !check {
        return Ok(Some(Mode::NotRequested));
    }
    let Some(modes) = value.get("modes").filter(|v| !v.is_null()) else {
        return Ok(Some(Mode::NotOffered));
    };
    let active = id(&modes["currentModeId"])?;
    let rows = modes["availableModes"]
        .as_array()
        .filter(|a| (1..=32).contains(&a.len()))
        .ok_or(Stage::ProtocolMismatch)?;
    let mut seen = HashSet::new();
    for row in rows {
        if !seen.insert(id(&row["id"])?)
            || !row["name"]
                .as_str()
                .is_some_and(|n| !n.is_empty() && n.len() <= 256)
        {
            return Err(Stage::ProtocolMismatch);
        }
    }
    if !seen.contains(active) {
        return Err(Stage::ProtocolMismatch);
    }
    if let Some(options) = value.get("configOptions").filter(|v| !v.is_null()) {
        let mut option = false;
        for item in options
            .as_array()
            .filter(|a| a.len() <= 64)
            .ok_or(Stage::ProtocolMismatch)?
        {
            if !item.is_object() {
                return Err(Stage::ProtocolMismatch);
            }
            if item["category"] == "mode" || item["id"] == "mode" {
                if option || item["currentValue"] != active {
                    return Err(Stage::ProtocolMismatch);
                }
                option = true;
            }
        }
    }
    Ok(if active == "plan" {
        Some(Mode::AlreadyPlan)
    } else if seen.contains("plan") {
        None
    } else {
        Some(Mode::NotOffered)
    })
}

enum Answer {
    Result(Value),
    Rejected(i64),
}

#[derive(Default)]
struct Events {
    session: Option<String>,
    switching: bool,
    confirmed: bool,
    seen: usize,
}

impl Events {
    fn notification(&mut self, frame: &Value) -> Checked<()> {
        let params = &frame["params"];
        let update = &params["update"];
        if !shape(frame, &["jsonrpc", "method", "params"], &[])
            || frame["method"] != "session/update"
            || !shape(params, &["sessionId", "update"], &["_meta"])
            || self.session.as_deref() != Some(id(&params["sessionId"])?)
            || self.seen >= MAX_NOTIFICATIONS
        {
            return Err(Stage::ProtocolMismatch);
        }
        self.seen += 1;
        match update["sessionUpdate"].as_str() {
            Some("available_commands_update")
                if shape(update, &["sessionUpdate", "availableCommands"], &["_meta"])
                    && update["availableCommands"].as_array().is_some_and(|a| {
                        a.len() <= 64
                            && a.iter()
                                .all(|v| v["name"].is_string() && v["description"].is_string())
                    }) =>
            {
                Ok(())
            }
            Some("current_mode_update")
                if self.switching
                    && !self.confirmed
                    && shape(update, &["sessionUpdate", "currentModeId"], &["_meta"])
                    && update["currentModeId"] == "plan" =>
            {
                self.confirmed = true;
                Ok(())
            }
            _ => Err(Stage::ProtocolMismatch),
        }
    }

    async fn reply(
        &mut self,
        reader: &mut (impl AsyncBufRead + Unpin),
        expected: Option<&str>,
    ) -> Checked<Option<Answer>> {
        loop {
            let mut line = Vec::new();
            let mut capped = (&mut *reader).take(MAX_LINE as u64 + 1);
            let read = read_bounded_line(&mut capped, &mut line, MAX_LINE)
                .await
                .map_err(|_| Stage::ProtocolMismatch)?;
            if matches!(read, LineRead::Eof) && expected.is_none() {
                return Ok(None);
            }
            if !matches!(read, LineRead::Line)
                || !line.ends_with(b"\n")
                || !json_fields::unique(&line)
            {
                return Err(Stage::ProtocolMismatch);
            }
            let frame: Value =
                serde_json::from_slice(&line).map_err(|_| Stage::ProtocolMismatch)?;
            if frame["jsonrpc"] != "2.0" {
                return Err(Stage::ProtocolMismatch);
            }
            if frame.get("id").is_none() {
                self.notification(&frame)?;
                continue;
            }
            if expected.is_none() || frame["id"].as_str() != expected {
                return Err(Stage::ProtocolMismatch);
            }
            if shape(&frame, &["jsonrpc", "id", "result"], &[]) && frame["result"].is_object() {
                return Ok(Some(Answer::Result(frame["result"].clone())));
            }
            if shape(&frame, &["jsonrpc", "id", "error"], &[])
                && frame["error"]["message"].is_string()
            {
                let code = frame["error"]["code"]
                    .as_i64()
                    .ok_or(Stage::ProtocolMismatch)?;
                return Ok(Some(Answer::Rejected(code)));
            }
            // In particular do not reply to a tool, filesystem, credential,
            // permission or terminal request, even with a known request ID.
            return Err(Stage::ProtocolMismatch);
        }
    }

    async fn request(
        &mut self,
        writer: &mut (impl AsyncWrite + Unpin),
        reader: &mut (impl AsyncBufRead + Unpin),
        current: &(dyn Fn() -> bool + Sync + Send),
        method: &str,
        params: Value,
    ) -> Checked<Answer> {
        let key = Uuid::new_v4().to_string();
        let request = json!({"jsonrpc":"2.0","id":key,"method":method,"params":params}).to_string();
        write_guarded_decision(writer, &request, current)
            .await
            .map_err(|_| Stage::ProtocolMismatch)?;
        self.reply(reader, Some(&key))
            .await?
            .ok_or(Stage::ProtocolMismatch)
    }
}

pub(super) async fn exchange(
    pin: &Pin,
    check_plan: bool,
    mut writer: impl AsyncWrite + Unpin,
    mut reader: impl AsyncBufRead + Unpin,
    current: &(dyn Fn() -> bool + Sync + Send),
) -> Checked<Observation> {
    let mut events = Events::default();
    let init = events
        .request(
            &mut writer,
            &mut reader,
            current,
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{},
            "clientInfo":{"name":"taomni-orch","version":env!("CARGO_PKG_VERSION")}}),
        )
        .await?;
    let Answer::Result(hello_result) = init else {
        return Err(Stage::ProtocolMismatch);
    };
    let load = hello(pin, &hello_result)?;
    let new = events
        .request(
            &mut writer,
            &mut reader,
            current,
            "session/new",
            json!({"cwd":"/workspace","mcpServers":[]}),
        )
        .await?;
    let mut observation = Observation {
        stage: Stage::Opened,
        load: Some(load),
        mode: None,
    };
    match new {
        Answer::Rejected(-32000) => observation.stage = Stage::AuthenticationRequired,
        Answer::Rejected(_) => observation.stage = Stage::SessionDenied,
        Answer::Result(session) => {
            let session_id = id(&session["sessionId"])?;
            events.session = Some(session_id.to_owned());
            observation.mode = mode(&session, check_plan)?;
            if observation.mode.is_none() {
                events.switching = true;
                let change = events
                    .request(
                        &mut writer,
                        &mut reader,
                        current,
                        "session/set_mode",
                        json!({"sessionId":session_id,"modeId":"plan"}),
                    )
                    .await?;
                let result = match change {
                    Answer::Rejected(_) if !events.confirmed => {
                        events.switching = false;
                        Mode::Refused
                    }
                    Answer::Result(value) if shape(&value, &[], &["_meta"]) => Mode::Acknowledged,
                    _ => return Err(Stage::ProtocolMismatch),
                };
                observation.mode = Some(result);
            }
        }
    }
    // Close stdin first. A valid result followed by an unsolicited request,
    // a conflicting mode or another reply cannot be accepted as a clean run.
    writer
        .shutdown()
        .await
        .map_err(|_| Stage::ProtocolMismatch)?;
    drop(writer);
    events.reply(&mut reader, None).await?;
    if events.confirmed {
        observation.mode = Some(Mode::Confirmed);
    }
    Ok(observation)
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
