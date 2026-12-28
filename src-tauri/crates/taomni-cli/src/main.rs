//! Taomni orchestration CLI (`taomni-cli`) — §3.2, §3.3, §11.1 (TASK-06, TASK-15).
//! Stdout emits exactly one UTF-8 JSON object when `--json` is passed; diagnostics go to stderr.
//! Exit codes: 0 ok/queued, 2 input error, 3 auth/scope denied, 4 state conflict, 5 conn/version, 6 effect unknown.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(target_os = "linux")]
mod delegate_stdio;
mod document_undo;
mod isolation_check;
#[cfg(target_os = "linux")]
mod model_bridge;
mod profile_privacy;
mod receipt;
mod transport_identity;
#[cfg(target_os = "linux")]
mod verified_worker;

const PROTOCOL_V1: &str = "taomni.orchestration.contract.v1";
const MAX_BODY_FILE_BYTES: u64 = 512 * 1024;
const MAX_FRAME_BYTES: usize = 1024 * 1024;

const ORCHESTRATION_SKILL_DOC: &str = r#"# Taomni Orchestration CLI Skill (v1)

Pass --lease-stdin and supply the scoped lease on an inherited private pipe. Never place credentials on the command line.

Commands:
- `taomni-cli orchestration status --lease-stdin --json`
- `taomni-cli orchestration redis-version --session-id <id> --lease-stdin --json` consumes a single version snapshot released by the desktop for this worker.
- `taomni-cli orchestration file-stat --path <worktree-relative-file> --lease-stdin --json` inspects one regular file without reading its contents (Unix; requires fs.stat and worktree:read).
- `taomni-cli orchestration git-branch --lease-stdin --json` reads only the live worker's registered branch and current HEAD reference (supported Unix linked worktrees; requires git.branch scope).
- `taomni-cli orchestration document-edit --path <relative-file> --body-file <local-filename> --expected-sha256 <digest-or-ABSENT> [--approval-id <id>] --lease-stdin --json` proposes one UTF-8 file change. Use a regular single-link file in the working directory. After personal approval repeat with the same file and a fresh request ID. The aliases `note-write` and `note-undo` require notes.write and affect worktree files only.
- `taomni-cli orchestration document-undo --path <relative-file> --undo-id <id> --expected-sha256 <current> --restore-sha256 <original> [--approval-id <id>] --lease-stdin --json` requests one personal approval to undo a prior document edit. Use a fresh request ID with the returned approval ID after approval. Requires the same active worker, target and worktree. Use `--status` without an approval ID and with a fresh request ID for a read-only file check.
- `taomni-cli orchestration viewer-docx --path <worktree-relative-docx> --lease-stdin --json` reads bounded direct body paragraph text, not the whole rendered DOCX; requires viewer.read_docx and worktree:read (Unix).
- `taomni-cli orchestration sqlite-describe --db-path <worktree-relative-path> --table <name> [--approval-id <id>] --lease-stdin --json` requests a one-time SQLite table-metadata approval without reading rows; after the desktop approves the exact projection, supply the returned approval ID.
- `taomni-cli orchestration task-list [--run-id <id>] --lease-stdin --json`
- `taomni-cli orchestration task-create --run-id <id> --title <t> --agent <a> [--parent-task-id <id>] [--scope <s>] [--spec-file <p>] --lease-stdin --json`
- `taomni-cli orchestration progress --task-id <id> --note <text> --lease-stdin --json`
- `taomni-cli orchestration check --mailbox-id <id> --lease-stdin --json`
- `taomni-cli orchestration send --run-id <id> --mailbox-id <id> --type <t> --body <text>|--body-file <path> [--recipient <id>] --lease-stdin --json`
- `taomni-cli orchestration ack --mailbox-id <id> --delivery-id <id> --generation <n> --lease-stdin --json`
- `taomni-cli orchestration ask --dispatch-id <id> --body <text>|--body-file <path> --lease-stdin --json`
- `taomni-cli orchestration answer --question-id <id> --dispatch-id <id> --revision <r> --body <text>|--body-file <path> --lease-stdin --json`
- `taomni-cli orchestration worker-done --task-id <id> --dispatch-id <id> --revision <rev> --outcome succeeded|failed [--evidence-ref <ref>] --lease-stdin --json`
- `taomni-cli orchestration worker-stop --task-id <id> --lease-stdin --json`
- `taomni-cli orchestration worker-abandon --dispatch-id <id> --lease-stdin --json`
- `taomni-cli orchestration gate-resolve --gate-id <id> --revision <r> --decision allow|deny --lease-stdin --json`
- `taomni-cli skills get orchestration`

Local maintenance (no lease or connection):
- Windows: close Taomni and back up the profile. `taomni-cli orchestration profile-privacy --profile-dir <absolute-path> --json` previews removal of read sharing on the Agent database, journals and writer lock in a private directory. Repeat with `--confirm-review <review>` before --json to apply. On interruption preview again. For a read-shared desktop data directory, insert `--include-profile-root` immediately after `profile-privacy` on both calls. Review `changesProfileRoot` before confirming. This also restricts the directory and future child inheritance. Existing non-Agent files are not rewritten. The three desktop databases must be present and offline. Never use this on untrusted data or a directory shared by other applications.
- Windows and signed macOS bundle isolation diagnostics: `taomni-cli orchestration isolation-check --json` checks the paired helper only. It accepts no executable, target, account or profile. A verified helper does not enable an external provider.
- Windows worker leases: after verifying the private profile, use `taomni-cli orchestration profile-privacy --worker-leases --profile-dir <absolute-path> --json` offline. Check changeDirectories and changeFiles. Repeat the identical scope with `--confirm-review <review>` before --json to protect known slots. Unknown entries, more than 512 dispatches, links and untrusted writers require investigation. No credentials are opened for content or deleted.
- `taomni-cli orchestration proof-cleanup --json` previews expired private CLI proofs for all profiles of this OS user in the current runtime directory. Add `--confirm-expired` to recheck and remove proofs at least 24 hours old. No task is repeated. Live proofs and unverified files are preserved.

Flags:
- `--retry-request <requestId>`: read only the minimal receipt for identical arguments on the same live Core (24h). Never repeats the command.
- `--full`: emit full untruncated response payload
- `--body-file <path>` / `--spec-file <path>`: read regular UTF-8 files (≤ 512 KiB, no symlinks)

Exit codes:
- 0: success or queued
- 2: invalid input / param mismatch
- 3: unauthorized / scope denied
- 4: state conflict / stale revision / fenced
- 5: runtime unavailable / connection or version error
- 6: external effect unknown (manual reconciliation required)
"#;

/// Compatibility only. The private transport and the current lease still
/// authenticate the peer independently of this public build identifier.
fn cli_pairing() -> String {
    use sha2::{Digest, Sha256};
    let wire =
        include_str!("../../../../contracts/orchestration.v1.schema.json").replace("\r\n", "\n");
    format!(
        "pair:{}:{}",
        env!("CARGO_PKG_VERSION"),
        hex::encode(Sha256::digest(wire.as_bytes()))
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveryFile {
    cli_pairing: String,
    protocol: String,
    generation: String,
    instance_id: String,
    endpoint: String,
    #[serde(default)]
    transport: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestProof {
    instance_id: String,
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
    let sym = std::fs::symlink_metadata(path).map_err(|e| format!("cannot stat file: {e}"))?;
    if sym.file_type().is_symlink() {
        return Err("file argument must not be a symlink".to_string());
    }
    if !sym.is_file() {
        return Err("body-file must be a regular file".to_string());
    }
    if sym.len() > MAX_BODY_FILE_BYTES {
        return Err(format!("body-file exceeds {} bytes", MAX_BODY_FILE_BYTES));
    }
    std::fs::read_to_string(path).map_err(|e| format!("failed to read UTF-8 file: {e}"))
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn flag_values(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn read_body_or_file(args: &[String]) -> Result<String, (&'static str, String)> {
    if let Some(file) = flag_value(args, "--body-file") {
        read_safe_body_file(Path::new(&file)).map_err(|e| ("cli.invalidBodyFile", e))
    } else if let Some(b) = flag_value(args, "--body") {
        Ok(b)
    } else {
        Err(("cli.missingBody", "missing --body or --body-file".into()))
    }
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
    let raw = transport_identity::read_discovery(&disc_path).map_err(|e| {
        format!(
            "Taomni runtime discovery file not found at {}: {e}",
            disc_path.display()
        )
    })?;
    let discovery: DiscoveryFile =
        serde_json::from_str(&raw).map_err(|_| "invalid discovery file".to_string())?;
    transport_identity::validate_discovery(&discovery)?;
    Ok(discovery)
}

#[cfg(unix)]
fn send_framed_request(endpoint: &str, payload: &Value) -> Result<Value, String> {
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = UnixStream::connect(endpoint)
        .map_err(|e| format!("failed to connect to orchestration socket {endpoint}: {e}"))?;
    transport_identity::verify_peer(&stream)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err("request exceeds 1 MiB frame limit".to_string());
    }
    stream
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .map_err(|e| e.to_string())?;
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

#[cfg(windows)]
fn send_framed_request(endpoint: &str, payload: &Value) -> Result<Value, String> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use taomni_profile_locks::windows_identity::PIPE_SECURITY_IDENTIFICATION;
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        // Even a malicious same-user endpoint cannot impersonate the CLI
        // with its privileges; the server may only identify the writer.
        .security_qos_flags(PIPE_SECURITY_IDENTIFICATION)
        .open(endpoint)
        .map_err(|e| format!("failed to open Windows named pipe {endpoint}: {e}"))?;
    transport_identity::verify_peer(&pipe)?;
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err("request exceeds 1 MiB frame limit".to_string());
    }
    pipe.write_all(&(bytes.len() as u32).to_be_bytes())
        .map_err(|e| e.to_string())?;
    pipe.write_all(&bytes).map_err(|e| e.to_string())?;
    pipe.flush().map_err(|e| e.to_string())?;
    let mut len_buf = [0u8; 4];
    pipe.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
    let resp_len = u32::from_be_bytes(len_buf) as usize;
    if resp_len == 0 || resp_len > MAX_FRAME_BYTES {
        return Err(format!("invalid response frame length {resp_len}"));
    }
    let mut resp_buf = vec![0u8; resp_len];
    pipe.read_exact(&mut resp_buf).map_err(|e| e.to_string())?;
    serde_json::from_slice(&resp_buf).map_err(|e| format!("invalid response JSON: {e}"))
}

fn parse_subcommand(
    subcmd: &str,
    args: &[String],
) -> Result<(&'static str, Value), (&'static str, String)> {
    match subcmd {
        "status" => Ok(("settings.get", json!({}))),
        "document-undo" | "document-edit" | "note-write" | "note-undo" => {
            document_undo::parse(args)
        }
        "file-stat" => {
            let path = flag_value(args, "--path")
                .filter(|path| !path.is_empty() && path.len() <= 1024)
                .ok_or(("cli.missingPath", "missing or invalid --path".into()))?;
            Ok(("domain.execute", json!({"action":"fs.stat","path":path})))
        }
        "git-branch" => Ok(("domain.execute", json!({"action":"git.branch"}))),
        "viewer-docx" => {
            let path = flag_value(args, "--path")
                .filter(|value| !value.is_empty() && value.len() <= 1024)
                .ok_or(("cli.missingPath", "missing or invalid --path".into()))?;
            Ok((
                "domain.execute",
                json!({"action":"viewer.read_docx","path":path}),
            ))
        }
        "sqlite-describe" => {
            let db_path = flag_value(args, "--db-path")
                .filter(|value| !value.is_empty() && value.len() <= 512)
                .ok_or(("cli.missingDbPath", "missing --db-path".into()))?;
            let table = flag_value(args, "--table")
                .filter(|value| !value.is_empty() && value.len() <= 128)
                .ok_or(("cli.missingTable", "missing --table".into()))?;
            let mut params = json!({"action":"db.describe_table","engine":"sqlite","dbPath":db_path,"tableName":table});
            if let Some(approval) = flag_value(args, "--approval-id") {
                params["approvalId"] = json!(approval);
            }
            Ok(("domain.execute", params))
        }
        "redis-version" => {
            let session = flag_value(args, "--session-id")
                .filter(|id| !id.trim().is_empty() && id.len() <= 256)
                .ok_or(("cli.missingSessionId", "missing --session-id".into()))?;
            Ok((
                "domain.execute",
                json!({"action":"redis.info_readonly","engine":"redis","targetSessionId":session}),
            ))
        }
        "task-list" => {
            let mut p = json!({});
            if let Some(r) = flag_value(args, "--run-id") {
                p["runId"] = json!(r);
            }
            Ok(("task.list", p))
        }
        "task-create" => {
            let run_id = flag_value(args, "--run-id")
                .ok_or(("cli.missingRunId", "missing --run-id".into()))?;
            let title = flag_value(args, "--title")
                .ok_or(("cli.missingTitle", "missing --title".into()))?;
            let agent = flag_value(args, "--agent").unwrap_or_else(|| "Claude Code".into());
            let parent = flag_value(args, "--parent-task-id");
            let branch = flag_value(args, "--branch");
            let depends_on = flag_values(args, "--depends-on");
            let requested_scope = flag_values(args, "--scope");
            let spec = if let Some(sf) = flag_value(args, "--spec-file") {
                let raw =
                    read_safe_body_file(Path::new(&sf)).map_err(|e| ("cli.invalidSpecFile", e))?;
                serde_json::from_str::<Value>(&raw)
                    .map_err(|e| ("cli.invalidSpecFile", e.to_string()))?
            } else {
                json!({})
            };
            Ok((
                "task.create",
                json!({
                    "runId": run_id,
                    "title": title,
                    "agentId": agent,
                    "parentTaskId": parent,
                    "dependsOn": depends_on,
                    "spec": spec,
                    "requestedScope": requested_scope,
                    "branch": branch
                }),
            ))
        }
        "progress" => {
            let task_id = flag_value(args, "--task-id")
                .ok_or(("cli.missingTaskId", "missing --task-id".into()))?;
            let note =
                flag_value(args, "--note").ok_or(("cli.missingNote", "missing --note".into()))?;
            Ok(("task.progress", json!({ "taskId": task_id, "note": note })))
        }
        "check" => {
            let mailbox_id = flag_value(args, "--mailbox-id")
                .ok_or(("cli.missingMailboxId", "missing --mailbox-id".into()))?;
            Ok(("mail.check", json!({ "mailboxId": mailbox_id })))
        }
        "send" => {
            let run_id = flag_value(args, "--run-id")
                .ok_or(("cli.missingRunId", "missing --run-id".into()))?;
            let mailbox_id = flag_value(args, "--mailbox-id")
                .ok_or(("cli.missingMailboxId", "missing --mailbox-id".into()))?;
            let msg_type = flag_value(args, "--type").unwrap_or_else(|| "note".into());
            let body = read_body_or_file(args)?;
            let recipients = flag_values(args, "--recipient");
            Ok((
                "mail.send",
                json!({
                    "runId": run_id,
                    "mailboxId": mailbox_id,
                    "recipients": recipients,
                    "messageType": msg_type,
                    "body": body
                }),
            ))
        }
        "ack" => {
            let mailbox_id = flag_value(args, "--mailbox-id")
                .ok_or(("cli.missingAckFlags", "missing --mailbox-id".into()))?;
            let delivery_id = flag_value(args, "--delivery-id")
                .ok_or(("cli.missingAckFlags", "missing --delivery-id".into()))?;
            let gen_str = flag_value(args, "--generation")
                .ok_or(("cli.missingAckFlags", "missing --generation".into()))?;
            let consumer_generation = gen_str
                .parse::<u64>()
                .map_err(|_| ("cli.invalidGeneration", "invalid --generation".into()))?;
            Ok((
                "mail.ack",
                json!({
                    "mailboxId": mailbox_id,
                    "deliveryId": delivery_id,
                    "consumerGeneration": consumer_generation
                }),
            ))
        }
        "ask" => {
            let dispatch_id = flag_value(args, "--dispatch-id")
                .ok_or(("cli.missingDispatchId", "missing --dispatch-id".into()))?;
            let body = read_body_or_file(args)?;
            Ok((
                "question.ask",
                json!({ "dispatchId": dispatch_id, "body": body }),
            ))
        }
        "answer" => {
            let question_id = flag_value(args, "--question-id")
                .ok_or(("cli.missingQuestionId", "missing --question-id".into()))?;
            let dispatch_id = flag_value(args, "--dispatch-id")
                .ok_or(("cli.missingDispatchId", "missing --dispatch-id".into()))?;
            let revision = flag_value(args, "--revision")
                .ok_or(("cli.missingRevision", "missing --revision".into()))?;
            let body = read_body_or_file(args)?;
            Ok((
                "question.answer",
                json!({
                    "questionId": question_id,
                    "dispatchId": dispatch_id,
                    "revision": revision,
                    "body": body
                }),
            ))
        }
        "worker-done" => {
            let task_id = flag_value(args, "--task-id")
                .ok_or(("cli.missingWorkerDoneFlags", "missing --task-id".into()))?;
            let dispatch_id = flag_value(args, "--dispatch-id")
                .ok_or(("cli.missingWorkerDoneFlags", "missing --dispatch-id".into()))?;
            let revision = flag_value(args, "--revision")
                .ok_or(("cli.missingWorkerDoneFlags", "missing --revision".into()))?;
            let outcome = flag_value(args, "--outcome")
                .ok_or(("cli.missingWorkerDoneFlags", "missing --outcome".into()))?;
            if outcome != "succeeded" && outcome != "failed" {
                return Err((
                    "cli.invalidOutcome",
                    "outcome must be succeeded|failed".into(),
                ));
            }
            let evidence_refs = flag_values(args, "--evidence-ref");
            Ok((
                "worker.done",
                json!({
                    "taskId": task_id,
                    "dispatchId": dispatch_id,
                    "revision": revision,
                    "outcome": outcome,
                    "evidenceRefs": evidence_refs
                }),
            ))
        }
        "worker-stop" => {
            let task_id = flag_value(args, "--task-id")
                .ok_or(("cli.missingTaskId", "missing --task-id".into()))?;
            Ok(("worker.stop", json!({ "taskId": task_id })))
        }
        "worker-abandon" => {
            let dispatch_id = flag_value(args, "--dispatch-id")
                .ok_or(("cli.missingDispatchId", "missing --dispatch-id".into()))?;
            Ok(("worker.abandon", json!({ "dispatchId": dispatch_id })))
        }
        "gate-resolve" => {
            let gate_id = flag_value(args, "--gate-id")
                .ok_or(("cli.missingGateId", "missing --gate-id".into()))?;
            let revision = flag_value(args, "--revision")
                .ok_or(("cli.missingRevision", "missing --revision".into()))?;
            let decision = flag_value(args, "--decision")
                .ok_or(("cli.missingDecision", "missing --decision".into()))?;
            Ok((
                "gate.resolve",
                json!({ "gateId": gate_id, "revision": revision, "decision": decision }),
            ))
        }
        _ => Err((
            "cli.unknownSubcommand",
            format!("unknown subcommand: {subcmd}"),
        )),
    }
}

fn request_envelope(
    discovery: &DiscoveryFile,
    lease_token: Option<&str>,
    request_id: &str,
    command: &str,
    params: Value,
) -> (RequestProof, Value) {
    let mut params = params;
    params.sort_all_objects();
    let proof = RequestProof {
        instance_id: discovery.instance_id.clone(),
        request_id: request_id.to_owned(),
        command: command.to_string(),
        args_hash: sha256_hex(&params.to_string()),
        generation: discovery.generation.clone(),
    };

    let envelope = json!({
        "handshake": {
            "protocol": PROTOCOL_V1,
            "capabilities": ["cli", cli_pairing()],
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

    (proof, envelope)
}

fn run_cli(args: &[String]) -> ExitCode {
    #[cfg(target_os = "linux")]
    if args == ["orchestration", "delegate-mcp"] {
        return delegate_stdio::run();
    }
    if args.len() >= 3 && args[0] == "skills" && args[1] == "get" && args[2] == "orchestration" {
        let _ = writeln!(std::io::stdout(), "{ORCHESTRATION_SKILL_DOC}");
        return ExitCode::from(0);
    }
    if args.first().map(String::as_str) != Some("orchestration") || args.len() < 2 {
        return emit_json_and_exit(
            &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.usage"}}),
            2,
        );
    }
    let subcmd = args[1].as_str();
    if subcmd == "isolation-check" {
        return isolation_check::run(&args[2..]);
    }
    if subcmd == "profile-privacy" {
        return profile_privacy::run(&args[2..]);
    }
    if subcmd == "proof-cleanup" {
        return receipt::maintenance::run(&args[2..]);
    }
    let profile_dir = flag_value(args, "--profile-dir");
    let (request_id, query) = match receipt::request_id(args) {
        Some(v) => v,
        None => {
            return emit_json_and_exit(
                &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.invalidRequestId"}}),
                2,
            );
        }
    };
    let _full = args.iter().any(|a| a == "--full");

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

    let (command, params) = match parse_subcommand(subcmd, args) {
        Ok(pair) => pair,
        Err((key, detail)) => {
            eprintln!("{detail}");
            return emit_json_and_exit(
                &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":key}}),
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

    let (proof, envelope) = request_envelope(
        &discovery,
        lease_token.as_deref(),
        &request_id,
        command,
        params,
    );
    let envelope = match receipt::prepare(&proof, envelope, query) {
        Ok(frame) => frame,
        Err(_) => {
            return emit_json_and_exit(
                &json!({
                    "ok":false, "requestId":request_id,
                    "error":{"code":"CONFLICT","messageKey":"cli.privateProofUnavailable"}
                }),
                4,
            );
        }
    };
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
    #[cfg(windows)]
    if args.first().map(String::as_str) == Some(taomni_agent_isolation::CHILD) {
        return taomni_agent_isolation::child(&args[1..], env!("CARGO_PKG_VERSION"));
    }
    #[cfg(target_os = "linux")]
    if args.first().map(String::as_str) == Some("--taomni-model-bridge-v1") {
        return model_bridge::run(&args[1..]);
    }
    #[cfg(target_os = "linux")]
    if args.first().map(String::as_str) == Some("--taomni-verified-worker-v1") {
        return verified_worker::run(&args[1..]);
    }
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

    #[test]
    fn task_create_and_progress_parse_cleanly() {
        let args: Vec<String> = [
            "orchestration",
            "task-create",
            "--run-id",
            "r1",
            "--title",
            "Build parser",
            "--agent",
            "Claude Code",
            "--scope",
            "worktree:read",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let (cmd, params) = parse_subcommand("task-create", &args).unwrap();
        assert_eq!(cmd, "task.create");
        assert_eq!(params["requestedScope"], json!(["worktree:read"]));
    }
}

#[test]
fn redis_version_requests_only_a_released_snapshot() {
    assert!(parse_subcommand("redis-version", &[]).is_err());
    let (cmd, p) =
        parse_subcommand("redis-version", &["--session-id".into(), "s1".into()]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(
        p,
        json!({"action":"redis.info_readonly","engine":"redis","targetSessionId":"s1"})
    );
}

#[test]
fn sqlite_describe_requires_an_exact_path_and_table_and_supports_one_ticket() {
    assert!(parse_subcommand("sqlite-describe", &[]).is_err());
    let args = [
        "--db-path",
        "sample.sqlite3",
        "--table",
        "items",
        "--approval-id",
        "appr-1",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let (command, params) = parse_subcommand("sqlite-describe", &args).unwrap();
    assert_eq!(command, "domain.execute");
    assert_eq!(
        params,
        json!({"action":"db.describe_table","engine":"sqlite","dbPath":"sample.sqlite3","tableName":"items","approvalId":"appr-1"})
    );
}

#[test]
fn git_branch_command_has_no_caller_selected_repository_or_ref() {
    let (cmd, p) = parse_subcommand("git-branch", &[]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(p, json!({"action":"git.branch"}));
}

#[test]
fn viewer_docx_command_binds_only_relative_document_path() {
    assert!(parse_subcommand("viewer-docx", &[]).is_err());
    let (cmd, p) =
        parse_subcommand("viewer-docx", &["--path".into(), "docs/report.docx".into()]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(
        p,
        json!({"action":"viewer.read_docx","path":"docs/report.docx"})
    );
}

#[test]
fn file_stat_command_selects_only_relative_path() {
    assert!(parse_subcommand("file-stat", &[]).is_err());
    let (command, args) =
        parse_subcommand("file-stat", &["--path".into(), "docs/report.md".into()]).unwrap();
    assert_eq!(command, "domain.execute");
    assert_eq!(args, json!({"action":"fs.stat","path":"docs/report.md"}));
}
