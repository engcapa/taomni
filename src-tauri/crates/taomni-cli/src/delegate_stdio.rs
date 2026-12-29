//! One managed coordinator per stdio connection. Core reauthorizes every
//! operation including retries. This server exposes no P3 or generic RPC entry.
use super::{DiscoveryFile, find_discovery, request_envelope, send_framed_request, sha256_hex};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[path = "delegate_progress.rs"]
mod progress;
const AUDIENCE: &str = "taomni.orchestration.delegate.v1";
const LIMIT: u64 = 16 * 1024;
const MAX_REQUESTS: usize = 4096;
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn identifier(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        && !matches!(id, "." | "..")
}

fn lease(path: &Path, dispatch: &str) -> Option<String> {
    if !identifier(dispatch)
        || !path.is_absolute()
        || path.canonicalize().ok()? != path
        || !path.ends_with(
            Path::new(".leases")
                .join(dispatch)
                .join(format!("{dispatch}.delegate.lease")),
        )
    {
        return None;
    }
    let named = path.symlink_metadata().ok()?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o777 != 0o600
        || meta.uid() != unsafe { libc::geteuid() }
        || (meta.dev(), meta.ino()) != (named.dev(), named.ino())
    {
        return None;
    }
    let mut line = String::new();
    file.take(257).read_to_string(&mut line).ok()?;
    let value = line.strip_suffix('\n')?;
    let suffix = value.strip_prefix("lease-")?;
    (suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit())).then(|| value.to_owned())
}

fn supported_agent(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex" | "ACP · Gemini" | "acp-v2")
}

struct Binding {
    run: String,
    parent: String,
    dispatch: String,
    agent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Arguments {
    title: String,
    idempotency_key: String,
}

impl Binding {
    fn request(&self, args: Arguments) -> (String, Value) {
        let id = sha256_hex(&format!(
            "delegate-task/v1/{}/{}",
            self.dispatch, args.idempotency_key
        ));
        (
            id,
            json!({"action":"delegate.task","runId":self.run,"parentTaskId":self.parent,
            "agentId":self.agent,"title":args.title,"requestedScope":["worktree:read"],
            "spec":{"objective":args.title},"strictBudget":true}),
        )
    }
}

struct Client {
    bound: Binding,
    discovery: DiscoveryFile,
    lease_path: PathBuf,
    initial_digest: String,
}

impl Client {
    fn connect() -> Option<Self> {
        let get = |name| std::env::var(name).ok().filter(|v| identifier(v));
        let bound = Binding {
            run: get("TAOMNI_RUN_ID")?,
            parent: get("TAOMNI_TASK_ID")?,
            dispatch: get("TAOMNI_DISPATCH_ID")?,
            agent: std::env::var("TAOMNI_AGENT_ID").ok()?,
        };
        if !supported_agent(&bound.agent) {
            return None;
        }
        let discovery = find_discovery(None).ok()?;
        let lease_path = PathBuf::from(std::env::var_os("TAOMNI_LEASE_FILE")?);
        let initial_digest = sha256_hex(&lease(&lease_path, &bound.dispatch)?);
        Some(Self {
            bound,
            discovery,
            lease_path,
            initial_digest,
        })
    }

    fn delegate(&self, args: Arguments) -> Option<String> {
        let (request_id, params) = self.bound.request(args);
        let result = self.query(request_id, params)?;
        result
            .get("taskId")?
            .as_str()
            .filter(|s| identifier(s))
            .map(String::from)
    }

    fn query(&self, request_id: String, params: Value) -> Option<Value> {
        let current = find_discovery(None).ok()?;
        if current.endpoint != self.discovery.endpoint
            || current.instance_id != self.discovery.instance_id
            || current.generation != self.discovery.generation
        {
            return None;
        }
        let token = lease(&self.lease_path, &self.bound.dispatch)?;
        if sha256_hex(&token) != self.initial_digest {
            return None;
        }
        let (_, mut body) = request_envelope(
            &current,
            Some(&token),
            &request_id,
            "domain.execute",
            params,
        );
        body["handshake"]["capabilities"] = json!([AUDIENCE, super::cli_pairing()]);
        let response = send_framed_request(&current.endpoint, &body).ok()?;
        if response["ok"] != true || response["requestId"] != request_id {
            return None;
        }
        response.get("result").cloned()
    }
}

fn tool() -> Value {
    json!({"name":"delegate_task","description":"Create a read-only child task under this coordinator. Reuse the same key and title on uncertain delivery.",
        "inputSchema":{"type":"object","properties":{
            "title":{"type":"string","minLength":1,"maxLength":512},
            "idempotencyKey":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"}},
            "required":["title","idempotencyKey"],"additionalProperties":false}})
}

fn arguments(params: &Value) -> Option<Arguments> {
    if params["name"] != "delegate_task"
        || params
            .as_object()?
            .keys()
            .any(|k| !matches!(k.as_str(), "name" | "arguments" | "_meta"))
    {
        return None;
    }
    let args: Arguments = serde_json::from_value(params["arguments"].clone()).ok()?;
    let key = &args.idempotency_key;
    if !(1..=64).contains(&key.len())
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        || args.title.trim().is_empty()
        || args.title.chars().count() > 512
        || args.title.chars().any(char::is_control)
    {
        return None;
    }
    Some(args)
}

#[derive(Default)]
enum Phase {
    #[default]
    New,
    Negotiated,
    Ready,
}

fn failure(id: &Value, code: i32) -> Value {
    let message = match code {
        -32700 => "Parse error",
        -32601 => "Method not found",
        -32602 => "Invalid params",
        _ => "Invalid request",
    };
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

#[cfg(test)]
fn serve(
    reader: impl BufRead,
    writer: impl Write,
    delegate: impl FnMut(Arguments) -> Option<String>,
) -> io::Result<()> {
    serve_with_status(reader, writer, delegate, None)
}

fn serve_with_status(
    mut reader: impl BufRead,
    mut writer: impl Write,
    mut delegate: impl FnMut(Arguments) -> Option<String>,
    mut status: Option<&mut progress::Read<'_>>,
) -> io::Result<()> {
    let mut structured = false;
    let mut phase = Phase::New;
    let mut seen = HashSet::new();
    for _ in 0..MAX_REQUESTS {
        let mut line = Vec::new();
        let size = reader
            .by_ref()
            .take(LIMIT + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size as u64 > LIMIT || !line.ends_with(b"\n") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let reply = match serde_json::from_slice::<Value>(&line) {
            Err(_) => failure(&Value::Null, -32700),
            Ok(req)
                if req["jsonrpc"] != "2.0"
                    || !req["method"].is_string()
                    || req.get("result").is_some()
                    || req.get("error").is_some() =>
            {
                failure(&Value::Null, -32600)
            }
            Ok(req) if req.get("id").is_none() => {
                if req["method"] == "notifications/initialized"
                    && matches!(phase, Phase::Negotiated)
                {
                    phase = Phase::Ready;
                }
                // Synchronous calls finish before the next frame is read. A late cancellation
                // cannot undo a committed child. Parent cancellation cascades through Core.
                continue;
            }
            Ok(req) => {
                let id = &req["id"];
                let params = &req["params"];
                if !id.is_i64() && !id.as_str().is_some_and(|s| s.len() <= 128) {
                    failure(&Value::Null, -32600)
                } else if !seen.insert(id.to_string()) {
                    failure(id, -32600)
                } else {
                    let result=match req["method"].as_str().unwrap_or_default(){
                        "ping"=>Ok(json!({})),
                        "initialize" if matches!(phase,Phase::New)=>{
                            let version=params["protocolVersion"].as_str().unwrap_or_default();
                            if !VERSIONS.contains(&version) {Err(-32602)}else{
                                structured=matches!(version,"2025-11-25"|"2025-06-18");
                                phase=Phase::Negotiated;
                                Ok(json!({"protocolVersion":version,"capabilities":{"tools":{}},
                                    "serverInfo":{"name":"taomni-delegate","version":env!("CARGO_PKG_VERSION")}}))
                            }
                        }
                        _ if !matches!(phase,Phase::Ready)=>Err(-32600),
                        "tools/list"=>{
                            let mut tools=vec![tool()];
                            if status.is_some(){tools.push(progress::tool(structured));}
                            Ok(json!({"tools":tools}))
                        },
                        "tools/call" if params["name"]=="delegate_status"=>{
                            progress::call(params,structured,status.as_deref_mut())
                        },
                        "tools/call"=>arguments(params).ok_or(-32602).map(|args|{
                            let (error,text)=match delegate(args){
                                Some(task)=>(false,json!({"taskId":task}).to_string()),
                                None=>(true,"Delegation denied or unconfirmed. Retry only with the same key and title.".into()),
                            };
                            json!({"isError":error,"content":[{"type":"text","text":text}]})
                        }),
                        _=>Err(-32601)
                    };
                    match result {
                        Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
                        Err(code) => failure(id, code),
                    }
                }
            }
        };
        writeln!(writer, "{reply}")?;
        writer.flush()?;
    }
    Err(io::ErrorKind::InvalidData.into())
}

pub(super) fn run() -> ExitCode {
    let Some(client) = Client::connect() else {
        return ExitCode::from(3);
    };
    let mut read = |args| progress::query(&client, args);
    let callback: Option<&mut progress::Read<'_>> = match std::env::var_os("TAOMNI_DELEGATE_STATUS")
    {
        None => None,
        Some(flag) if flag == "1" => Some(&mut read),
        _ => return ExitCode::from(3),
    };
    match serve_with_status(
        io::stdin().lock(),
        io::stdout().lock(),
        |args| client.delegate(args),
        callback,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(5),
    }
}

#[cfg(test)]
#[path = "delegate_stdio_tests.rs"]
mod tests;
