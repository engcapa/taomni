//! One text-only ACP v1 turn for the explicitly selected, signed API plan.
//! No checkout reads, host credentials, tools or external destination.
//! The response stays in Core for the owner. Only an acknowledgement
//! travels back through this private socket.
use super::{IDLE, SOCKET};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    os::unix::net::UnixStream,
    process::ExitCode,
};
use uuid::Uuid;

const MAX_PACKET: u64 = 128 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet<P> {
    jsonrpc: String,
    id: u64,
    method: String,
    params: P,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Init {
    protocol_version: u32,
    client_capabilities: Empty,
    client_info: Info,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Info {
    name: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct New {
    cwd: String,
    mcp_servers: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Turn {
    session_id: String,
    prompt: [Text; 1],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    #[serde(rename = "type")]
    kind: String,
    text: String,
}

fn read<P: DeserializeOwned>(reader: &mut impl BufRead, id: u64, method: &str) -> Option<P> {
    let mut raw = Vec::new();
    reader
        .take(MAX_PACKET + 1)
        .read_until(b'\n', &mut raw)
        .ok()?;
    if raw.len() as u64 > MAX_PACKET || raw.pop() != Some(b'\n') {
        return None;
    }
    let request: Packet<P> = serde_json::from_slice(&raw).ok()?;
    (request.jsonrpc == "2.0" && request.id == id && request.method == method)
        .then_some(request.params)
}

fn answer(out: &mut impl Write, id: u64, result: Value) -> Option<()> {
    let message = json!({"jsonrpc":"2.0","id":id,"result":result});
    writeln!(out, "{message}").ok()?;
    out.flush().ok()
}

fn arguments(model: &str, limit: &str, args: &[String]) -> Option<u64> {
    let max = limit.parse::<u64>().ok()?;
    (args == ["--acp"]
        && (1..=8192).contains(&max)
        && limit == max.to_string()
        && (8..=96).contains(&model.len())
        && model.starts_with("gemini-")
        && model
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        && model
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && !model.contains(".."))
    .then_some(max)
}

fn acknowledged(raw: &[u8]) -> bool {
    if raw.len() > 8192 {
        return false;
    }
    let Some((head, body)) = std::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.split_once("\r\n\r\n"))
    else {
        return false;
    };
    if body != r#"{"received":true}"# {
        return false;
    }
    let mut lines = head.split("\r\n");
    if lines.next() != Some("HTTP/1.1 200 OK") {
        return false;
    }
    let mut length = false;
    let mut mime = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" if !length && value == body.len().to_string() => length = true,
            "content-type" if !mime && value == "application/json" => mime = true,
            "connection" if value.eq_ignore_ascii_case("close") => {}
            "date" | "cache-control" => {}
            _ => return false,
        }
    }
    length && mime
}

struct Plan<'a> {
    agent: &'static str,
    peer: &'static str,
    path: &'static str,
    model: &'a str,
    max: u64,
}

impl<'a> Plan<'a> {
    fn checked(provider: &str, model: &'a str, limit: &str, args: &[String]) -> Option<Self> {
        match provider {
            "google-gemini" => Some(Self {
                agent: "ACP · Gemini",
                peer: "taomni-gemini",
                path: "/v1/taomni/gemini",
                model,
                max: arguments(model, limit, args)?,
            }),
            "deepseek"
                if matches!(model, "deepseek-flash" | "deepseek-v4-pro") && args == ["--acp"] =>
            {
                let max = limit.parse::<u64>().ok()?;
                ((1..=8192).contains(&max) && limit == max.to_string()).then_some(Self {
                    agent: "DeepSeek API",
                    peer: "taomni-deepseek",
                    path: "/v1/taomni/deepseek",
                    model,
                    max,
                })
            }
            _ => None,
        }
    }
}

fn transmit(path: &'static str, message: &Value) -> bool {
    fn send(path: &str, message: &Value) -> io::Result<bool> {
        let mut peer = UnixStream::connect(SOCKET)?;
        peer.set_read_timeout(Some(IDLE))?;
        peer.set_write_timeout(Some(IDLE))?;
        let data = message.to_string();
        write!(
            peer,
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            data.len(),
            data
        )?;
        peer.flush()?;
        let mut reply = Vec::new();
        peer.take(8193).read_to_end(&mut reply)?;
        Ok(acknowledged(&reply))
    }
    send(path, message).unwrap_or(false)
}

fn serve(
    input: &mut impl BufRead,
    out: &mut impl Write,
    plan: &Plan<'_>,
    cwd: &str,
    session: &str,
    forward: impl FnOnce(&Value) -> bool,
) -> Option<()> {
    let init: Init = read(input, 1, "initialize")?;
    let Empty {} = init.client_capabilities;
    if init.protocol_version != 1
        || init.client_info.name != "taomni-orch"
        || init.client_info.version != env!("CARGO_PKG_VERSION")
    {
        return None;
    }
    answer(
        out,
        1,
        json!({"protocolVersion":1,"authMethods":[],
        "agentInfo":{"name":plan.peer,"version":env!("CARGO_PKG_VERSION")},
        "agentCapabilities":{"loadSession":false}}),
    )?;
    let new: New = read(input, 2, "session/new")?;
    if !new.mcp_servers.is_empty() || new.cwd != cwd || !cwd.starts_with('/') {
        return None;
    }
    answer(out, 2, json!({"sessionId":session}))?;
    let turn: Turn = read(input, 3, "session/prompt")?;
    let [prompt] = turn.prompt;
    if turn.session_id != session
        || prompt.kind != "text"
        || prompt.text.trim().is_empty()
        || prompt.text.len() > 16 * 1024
        || prompt.text.contains('\0')
    {
        return None;
    }
    let body = json!({"model":plan.model,"maxOutputTokens":plan.max,"sessionId":session,"text":prompt.text});
    if !forward(&body) {
        answer(out, 3, json!({"stopReason":"error"}))?;
        return None;
    }
    answer(out, 3, json!({"stopReason":"end_turn"}))?;
    // Keep the original physical connection alive until Core has received
    // the owner decision, cancelled the task, or closed its end. There is no
    // second prompt, retry, session/load or speculative continuation.
    let mut byte = [0u8; 1];
    match input.read(&mut byte) {
        Ok(0) => Some(()),
        _ => None,
    }
}

pub(super) fn run(provider: &str, model: &str, limit: &str, args: &[String]) -> ExitCode {
    let failed = ExitCode::from(5);
    let Some(plan) = Plan::checked(provider, model, limit, args) else {
        return failed;
    };
    if std::env::var("TAOMNI_AGENT_ID").as_deref() != Ok(plan.agent)
        || std::env::var("TAOMNI_WORKTREE_READ_ONLY").as_deref() != Ok("1")
    {
        return failed;
    }
    let Ok(cwd) = std::env::current_dir() else {
        return failed;
    };
    let Some(path) = cwd.to_str() else {
        return failed;
    };
    if serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        &plan,
        path,
        &Uuid::new_v4().to_string(),
        |message| transmit(plan.path, message),
    )
    .is_some()
    {
        ExitCode::SUCCESS
    } else {
        failed
    }
}

#[cfg(test)]
#[path = "model_gemini_tests.rs"]
mod tests;
