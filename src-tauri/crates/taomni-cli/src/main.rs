//! Taomni orchestration CLI (`taomni-cli`) — §3.2, §3.3, §11.1 (TASK-06, TASK-15).
//! Stdout emits exactly one UTF-8 JSON object when `--json` is passed; diagnostics go to stderr.
//! Exit codes: 0 ok/queued, 2 input error, 3 auth/scope denied, 4 state conflict, 5 conn/version, 6 effect unknown.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use uuid::Uuid;

const PROTOCOL_V1: &str = "taomni.orchestration.contract.v1";
const MAX_BODY_FILE_BYTES: u64 = 512 * 1024;
const MAX_FRAME_BYTES: usize = 1024 * 1024;

const ORCHESTRATION_SKILL_DOC: &str = r#"# Taomni Orchestration CLI Skill (v1)

Pass --lease-stdin and supply the scoped lease on an inherited private pipe. Never place credentials on the command line.

Commands:
- `taomni-cli orchestration status --lease-stdin --json`
- `taomni-cli orchestration check --mailbox-id <id> --json`
- `taomni-cli orchestration ask --dispatch-id <id> --body-file <path> --json`
- `taomni-cli orchestration worker-done --task-id <id> --dispatch-id <id> --revision <rev> --outcome succeeded|failed --json`
- `taomni-cli orchestration ack --mailbox-id <id> --delivery-id <id> --generation <n> --json`
- `taomni-cli skills get orchestration`

Exit codes:
- 0: success or queued
- 2: invalid input / param mismatch
- 3: unauthorized / scope denied
- 4: state conflict / stale revision / fenced
- 5: runtime unavailable / connection or version error
- 6: external effect unknown (manual reconciliation required)
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveryFile {
    protocol: String,
    generation: String,
    instance_id: String,
    endpoint: String,
    #[serde(default)]
    transport: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestProof {
    request_id: String,
    command: String,
    args_hash: String,
    generation: String,
}

fn sha256_hex(data: &str) -> String {
    let mut h = Sha256::new();
    h.update(data.as_bytes());
    hex::encode(h.finalize())
}

fn emit_json_and_exit(payload: &Value, code: u8) -> ExitCode {
    let line = serde_json::to_string(payload).unwrap_or_else(|_| "{\"ok\":false}".into());
    let _ = writeln!(std::io::stdout(), "{line}");
    ExitCode::from(code)
}

fn error_exit_code(code: &str) -> u8 {
    match code {
        "INVALID_INPUT" | "IDEMPOTENCY_PARAM_MISMATCH" => 2,
        "UNAUTHORIZED" | "SCOPE_DENIED" | "HUMAN_REQUIRED" | "VAULT_LOCKED" | "OUTPUT_BLOCKED" => 3,
        "CONFLICT" | "RUN_BUSY" | "DAG_CYCLE" | "TASK_NOT_READY" | "DISPATCH_FENCED"
        | "STALE_REVISION" | "EXPIRED" | "OWNER_CHANGED" | "PREVIEW_STALE" | "ANCHOR_OUTDATED" => 4,
        "EFFECT_UNKNOWN" => 6,
        _ => 5,
    }
}

fn read_safe_body_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read body file: {e}"))?;
    if !meta.is_file() {
        return Err("body-file must be a regular file".to_string());
    }
    if meta.len() > MAX_BODY_FILE_BYTES {
        return Err(format!("body-file exceeds {} bytes", MAX_BODY_FILE_BYTES));
    }
    std::fs::read_to_string(path).map_err(|e| format!("failed to read UTF-8 body file: {e}"))
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn find_discovery(profile_dir: Option<&str>) -> Result<DiscoveryFile, String> {
    let base = if let Some(dir) = profile_dir {
        PathBuf::from(dir)
    } else if let Ok(env_dir) = std::env::var("TAOMNI_PROFILE_DIR") {
        PathBuf::from(env_dir)
    } else {
        return Err(
            "No active Taomni profile specified; pass --profile-dir or set TAOMNI_PROFILE_DIR (will not auto-start Core)"
                .to_string(),
        );
    };
    let disc_path = base.join("orchestration.discovery.json");
    let raw = std::fs::read_to_string(&disc_path).map_err(|e| {
        format!(
            "Taomni runtime discovery file not found at {}: {e}",
            disc_path.display()
        )
    })?;
    serde_json::from_str(&raw).map_err(|e| format!("invalid discovery file: {e}"))
}

#[cfg(unix)]
fn send_framed_request(endpoint: &str, payload: &Value) -> Result<Value, String> {
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = UnixStream::connect(endpoint)
        .map_err(|e| format!("failed to connect to orchestration socket {endpoint}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err("request exceeds 1 MiB frame limit".to_string());
    }
    let len = (bytes.len() as u32).to_be_bytes();
    stream.write_all(&len).map_err(|e| e.to_string())?;
    stream.write_all(&bytes).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
    let resp_len = u32::from_be_bytes(len_buf) as usize;
    if resp_len == 0 || resp_len > MAX_FRAME_BYTES {
        return Err(format!("invalid response frame length {resp_len}"));
    }
    let mut resp_buf = vec![0u8; resp_len];
    stream
        .read_exact(&mut resp_buf)
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&resp_buf).map_err(|e| format!("invalid response JSON: {e}"))
}

#[cfg(not(unix))]
fn send_framed_request(_endpoint: &str, _payload: &Value) -> Result<Value, String> {
    Err("Named pipe transport requires Windows Core host".to_string())
}

fn run_cli(args: &[String]) -> ExitCode {
    if args.len() >= 3 && args[0] == "skills" && args[1] == "get" && args[2] == "orchestration" {
        let _ = writeln!(std::io::stdout(), "{ORCHESTRATION_SKILL_DOC}");
        return ExitCode::from(0);
    }
    if args.first().map(String::as_str) != Some("orchestration") || args.len() < 2 {
        return emit_json_and_exit(
            &json!({
                "ok": false,
                "error": { "code": "INVALID_INPUT", "messageKey": "cli.usage" }
            }),
            2,
        );
    }
    let subcmd = args[1].as_str();
    let profile_dir = flag_value(args, "--profile-dir");
    let request_id = flag_value(args, "--request-id").unwrap_or_else(|| Uuid::new_v4().to_string());
    if args.iter().any(|arg| arg == "--lease-token") {
        return emit_json_and_exit(
            &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.useLeaseStdin"}}),
            2,
        );
    }
    let lease_token = if args.iter().any(|arg| arg == "--lease-stdin") {
        use std::io::BufRead;
        let mut token = String::new();
        if std::io::stdin()
            .lock()
            .take(257)
            .read_line(&mut token)
            .is_err()
            || token.len() > 256
        {
            return emit_json_and_exit(
                &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.invalidLease"}}),
                2,
            );
        }
        Some(token.trim().to_owned())
    } else {
        None
    };

    let (command, params) = match subcmd {
        "check" => {
            let Some(mailbox_id) = flag_value(args, "--mailbox-id") else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.missingMailboxId"}}),
                    2,
                );
            };
            ("mail.check", json!({ "mailboxId": mailbox_id }))
        }
        "ask" => {
            let Some(dispatch_id) = flag_value(args, "--dispatch-id") else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.missingDispatchId"}}),
                    2,
                );
            };
            let body = if let Some(file) = flag_value(args, "--body-file") {
                match read_safe_body_file(Path::new(&file)) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("{e}");
                        return emit_json_and_exit(
                            &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.invalidBodyFile"}}),
                            2,
                        );
                    }
                }
            } else if let Some(b) = flag_value(args, "--body") {
                b
            } else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.missingBody"}}),
                    2,
                );
            };
            (
                "question.ask",
                json!({ "dispatchId": dispatch_id, "body": body }),
            )
        }
        "worker-done" => {
            let (Some(task_id), Some(dispatch_id), Some(revision), Some(outcome)) = (
                flag_value(args, "--task-id"),
                flag_value(args, "--dispatch-id"),
                flag_value(args, "--revision"),
                flag_value(args, "--outcome"),
            ) else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.missingWorkerDoneFlags"}}),
                    2,
                );
            };
            if outcome != "succeeded" && outcome != "failed" {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.invalidOutcome"}}),
                    2,
                );
            }
            (
                "worker.done",
                json!({
                    "taskId": task_id,
                    "dispatchId": dispatch_id,
                    "revision": revision,
                    "outcome": outcome,
                    "evidenceRefs": []
                }),
            )
        }
        "ack" => {
            let (Some(mailbox_id), Some(delivery_id), Some(gen_str)) = (
                flag_value(args, "--mailbox-id"),
                flag_value(args, "--delivery-id"),
                flag_value(args, "--generation"),
            ) else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.missingAckFlags"}}),
                    2,
                );
            };
            let Ok(consumer_generation) = gen_str.parse::<u64>() else {
                return emit_json_and_exit(
                    &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.invalidGeneration"}}),
                    2,
                );
            };
            (
                "mail.ack",
                json!({
                    "mailboxId": mailbox_id,
                    "deliveryId": delivery_id,
                    "consumerGeneration": consumer_generation
                }),
            )
        }
        "status" => ("settings.get", json!({})),
        _ => {
            return emit_json_and_exit(
                &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.unknownSubcommand"}}),
                2,
            );
        }
    };

    let discovery = match find_discovery(profile_dir.as_deref()) {
        Ok(d) => d,
        Err(msg) => {
            eprintln!("{msg}");
            return emit_json_and_exit(
                &json!({
                    "ok": false,
                    "requestId": request_id,
                    "error": { "code": "RUNTIME_UNAVAILABLE", "messageKey": "cli.discoveryFailed" }
                }),
                5,
            );
        }
    };

    let proof = RequestProof {
        request_id: request_id.clone(),
        command: command.to_string(),
        args_hash: sha256_hex(&params.to_string()),
        generation: discovery.generation.clone(),
    };
    let envelope = json!({
        "handshake": {
            "protocol": PROTOCOL_V1,
            "capabilities": ["cli"],
            "generation": discovery.generation,
            "instanceId": discovery.instance_id,
            "leaseToken": lease_token
        },
        "proof": proof,
        "request": {
            "protocol": PROTOCOL_V1,
            "requestId": request_id,
            "command": command,
            "params": params
        }
    });

    match send_framed_request(&discovery.endpoint, &envelope) {
        Ok(resp) => {
            let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if ok {
                emit_json_and_exit(&resp, 0)
            } else {
                let code = resp
                    .pointer("/error/code")
                    .and_then(Value::as_str)
                    .unwrap_or("RUNTIME_UNAVAILABLE");
                emit_json_and_exit(&resp, error_exit_code(code))
            }
        }
        Err(msg) => {
            eprintln!("{msg}");
            emit_json_and_exit(
                &json!({
                    "ok": false,
                    "requestId": request_id,
                    "error": { "code": "RUNTIME_UNAVAILABLE", "messageKey": "cli.transportError" }
                }),
                5,
            )
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_cli(&args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_code_mapping_matches_contract() {
        assert_eq!(error_exit_code("INVALID_INPUT"), 2);
        assert_eq!(error_exit_code("IDEMPOTENCY_PARAM_MISMATCH"), 2);
        assert_eq!(error_exit_code("UNAUTHORIZED"), 3);
        assert_eq!(error_exit_code("SCOPE_DENIED"), 3);
        assert_eq!(error_exit_code("DISPATCH_FENCED"), 4);
        assert_eq!(error_exit_code("STALE_REVISION"), 4);
        assert_eq!(error_exit_code("RUNTIME_UNAVAILABLE"), 5);
        assert_eq!(error_exit_code("EFFECT_UNKNOWN"), 6);
    }

    #[test]
    fn body_file_rejects_missing_or_directory() {
        assert!(read_safe_body_file(Path::new("/nonexistent/taomni-body.txt")).is_err());
        assert!(read_safe_body_file(Path::new("/tmp")).is_err());
    }

    #[test]
    fn skills_get_orchestration_exits_zero() {
        let args = vec!["skills".into(), "get".into(), "orchestration".into()];
        assert_eq!(run_cli(&args), ExitCode::from(0));
    }

    #[test]
    fn invalid_outcome_exits_two() {
        let args = vec![
            "orchestration".into(),
            "worker-done".into(),
            "--task-id".into(),
            "t-1".into(),
            "--dispatch-id".into(),
            "d-1".into(),
            "--revision".into(),
            "1".into(),
            "--outcome".into(),
            "maybe".into(),
        ];
        assert_eq!(run_cli(&args), ExitCode::from(2));
    }
}
