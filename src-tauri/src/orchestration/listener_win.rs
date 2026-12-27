//! Windows Named Pipe IPC listener with exact user SID/logon identity, remote-client rejection,
//! first-instance exclusivity, atomic discovery record, and clean shutdown (CR-15 / §3.3).
//!
//! Portable pipe-name & envelope validation helpers compile and are unit-tested on all platforms;
//! the Win32 Named Pipe server compiles on `#[cfg(windows)]` using standard Windows system DLLs
//! (`advapi32.dll`, `kernel32.dll`) without requiring extra crate dependencies.

use super::contract::{
    ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationError, OrchestrationResponse,
};
use super::ipc::{DiscoveryRecord, MAX_IPC_FRAME_BYTES, handle_ipc_envelope};
use super::service::OrchestrationService;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Deterministic, instance-scoped Windows Named Pipe path for `profile_root` and `instance_id`.
pub fn windows_pipe_name(profile_root: &Path, instance_id: &str) -> String {
    let mut h = Sha256::new();
    h.update(profile_root.to_string_lossy().as_bytes());
    let profile_hash = hex::encode(h.finalize());
    let clean_inst: String = instance_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    format!(r"\\.\pipe\taomni-orch-{}-{clean_inst}", &profile_hash[..16])
}

pub fn process_ipc_frame_bytes(
    service: &std::sync::Arc<OrchestrationService>,
    bytes: &[u8],
) -> Option<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > MAX_IPC_FRAME_BYTES {
        return None;
    }
    let frame: Value = serde_json::from_slice(bytes).ok()?;
    let proof = &frame["proof"];
    let req = &frame["request"];
    let hs_gen = &frame["handshake"]["generation"];
    let valid = proof["requestId"] == req["requestId"]
        && proof["generation"] == *hs_gen
        && proof["command"] == req["command"]
        && proof["argsHash"] == hex::encode(Sha256::digest(req["params"].to_string().as_bytes()));
    let response = if valid {
        handle_ipc_envelope(service, &service.leases, &frame, "cli")
    } else {
        OrchestrationResponse::failure(
            req["requestId"].as_str().unwrap_or("unknown"),
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidEnvelope"),
            None,
        )
    };
    let body = serde_json::to_vec(&response).ok()?;
    (body.len() <= MAX_IPC_FRAME_BYTES).then_some(body)
}

pub fn write_named_pipe_discovery(
    profile_root: &Path,
    generation: &str,
    instance_id: &str,
    pipe_name: &str,
) -> Result<PathBuf, String> {
    let record = profile_root.join("orchestration.discovery.json");
    let bytes = serde_json::to_vec(&DiscoveryRecord {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        generation: generation.into(),
        instance_id: instance_id.into(),
        endpoint: pipe_name.into(),
        transport: "named_pipe".into(),
    })
    .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::write_private_atomic(&record, &bytes, true)
        .map_err(|e| format!("unable to publish private Windows discovery: {e}"))?;
    #[cfg(not(windows))]
    {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(profile_root).map_err(|e| e.to_string())?;
        tmp.write_all(&bytes).map_err(|e| e.to_string())?;
        tmp.persist(&record).map_err(|e| e.to_string())?;
    }
    Ok(record)
}

pub fn remove_owned_pipe_discovery(record: &Path, instance_id: &str) {
    let belongs_to_instance = |raw: &[u8]| {
        serde_json::from_slice::<DiscoveryRecord>(raw)
            .is_ok_and(|parsed| parsed.instance_id == instance_id)
    };
    #[cfg(windows)]
    {
        // Check the parsed record and mark that exact opened, verified file
        // for deletion. Never delete a subsequently swapped path.
        let _ = taomni_profile_locks::windows_private_files::remove_private_if(
            record,
            16 * 1024,
            belongs_to_instance,
        );
    }
    #[cfg(not(windows))]
    if std::fs::read(record).is_ok_and(|raw| belongs_to_instance(&raw)) {
        let _ = std::fs::remove_file(record);
    }
}

/// Maximum per-frame read/write deadline so a stalled/half-frame client can NEVER block the pipe server (R3-14).
pub const WINDOWS_PIPE_FRAME_IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Portable async frame exchange helper with bounded read/write deadlines and cancellation support
/// shared by Windows Named Pipe transport AND portable half-frame/shutdown unit tests (R3-14).
pub async fn handle_framed_stream_with_cancel<S>(
    service: &std::sync::Arc<OrchestrationService>,
    stream: &mut S,
    cancel: &tokio_util::sync::CancellationToken,
    io_timeout: std::time::Duration,
) -> bool
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    handle_framed_stream_checked(service, stream, cancel, io_timeout, |_| true).await
}

async fn handle_framed_stream_checked<S>(
    service: &std::sync::Arc<OrchestrationService>,
    stream: &mut S,
    cancel: &tokio_util::sync::CancellationToken,
    io_timeout: std::time::Duration,
    verify_writer: impl FnOnce(&S) -> bool,
) -> bool
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut hdr = [0u8; 4];
    let hdr_ok = tokio::select! {
        _ = cancel.cancelled() => return false,
        res = tokio::time::timeout(io_timeout, stream.read_exact(&mut hdr)) => matches!(res, Ok(Ok(_))),
    };
    if !hdr_ok {
        return false;
    }
    let size = u32::from_be_bytes(hdr) as usize;
    if !(1..=MAX_IPC_FRAME_BYTES).contains(&size) {
        return false;
    }
    let mut buf = zeroize::Zeroizing::new(vec![0u8; size]);
    let body_ok = tokio::select! {
        _ = cancel.cancelled() => return false,
        res = tokio::time::timeout(io_timeout, stream.read_exact(&mut buf)) => matches!(res, Ok(Ok(_))),
    };
    if !body_ok || !verify_writer(stream) {
        return false;
    }
    let Some(resp) = process_ipc_frame_bytes(service, &buf) else {
        return false;
    };
    let len_bytes = (resp.len() as u32).to_be_bytes();
    let write_ok = tokio::select! {
        _ = cancel.cancelled() => return false,
        res = tokio::time::timeout(io_timeout, async {
            stream.write_all(&len_bytes).await?;
            stream.write_all(&resp).await?;
            stream.flush().await
        }) => matches!(res, Ok(Ok(()))),
    };
    write_ok
}

#[cfg(windows)]
pub(crate) struct WindowsPipeListener {
    cancel: tokio_util::sync::CancellationToken,
    handle: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    record: PathBuf,
    endpoint: PathBuf,
    instance_id: String,
}

#[cfg(windows)]
impl WindowsPipeListener {
    pub fn start(service: &std::sync::Arc<OrchestrationService>) -> Result<Self, String> {
        if service.is_frozen() {
            return Err("orchestration service is frozen".into());
        }
        let root = service.data_dir().ok_or("no profile")?;
        let instance_id = service.instance_id().to_owned();
        let pipe_name = windows_pipe_name(root, &instance_id);
        let root = root.to_owned();
        let record = root.join("orchestration.discovery.json");

        let cancel = tokio_util::sync::CancellationToken::new();
        let cancel_bg = cancel.clone();
        let weak = std::sync::Arc::downgrade(service);
        let pipe_bg = pipe_name.clone();
        let instance_bg = instance_id.clone();
        let generation = service.generation().to_owned();
        let record_bg = record.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let handle = std::thread::Builder::new()
            .name("fleet-ipc-winpipe".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                rt.block_on(async move {
                    use std::os::windows::io::AsHandle;
                    use taomni_profile_locks::windows_identity::{LogonIdentity, PipePeer};
                    use tokio::net::windows::named_pipe::ServerOptions;
                    let identity = match LogonIdentity::current() {
                        Ok(identity) => identity,
                        Err(e) => {
                            let _ =
                                ready_tx.send(Err(format!("pipe owner identity unavailable: {e}")));
                            return;
                        }
                    };
                    let mut opts = ServerOptions::new();
                    opts.first_pipe_instance(true)
                        .reject_remote_clients(true)
                        .max_instances(1);
                    // Hold the first instance for our entire listener lifetime.
                    // Never close/recreate it between clients or advertise a
                    // pipe that could not be created with the required DACL.
                    let mut server =
                        match create_owner_only_pipe(&opts, &pipe_bg, &identity.pipe_sddl()) {
                            Ok(server) => server,
                            Err(e) => {
                                let _ = ready_tx.send(Err(e.to_string()));
                                return;
                            }
                        };
                    if !identity.verify_pipe_dacl(server.as_handle()) {
                        let _ = ready_tx.send(Err("named pipe ACL verification failed".into()));
                        return;
                    }
                    if cancel_bg.is_cancelled() {
                        let _ = ready_tx.send(Err("listener startup cancelled".into()));
                        return;
                    }
                    if let Err(e) =
                        write_named_pipe_discovery(&root, &generation, &instance_bg, &pipe_bg)
                    {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                    if ready_tx.send(Ok(())).is_err() {
                        remove_owned_pipe_discovery(&record_bg, &instance_bg);
                        return;
                    }
                    while !cancel_bg.is_cancelled() {
                        let Some(svc) = weak.upgrade() else { break };
                        if svc.is_frozen() {
                            break;
                        }
                        let connected = tokio::select! {
                            _ = cancel_bg.cancelled() => break,
                            res = tokio::time::timeout(
                                std::time::Duration::from_millis(120),
                                server.connect(),
                            ) => res,
                        };
                        match connected {
                            Ok(Ok(())) => {
                                // The exact owner DACL, live peer identity,
                                // effective writer identity and application
                                // lease are all independent requirements.
                                if identity.verify_peer(server.as_handle(), PipePeer::Client)
                                    && identity.verify_pipe_dacl(server.as_handle())
                                {
                                    let replied = handle_framed_stream_checked(
                                        &svc,
                                        &mut server,
                                        &cancel_bg,
                                        WINDOWS_PIPE_FRAME_IO_TIMEOUT,
                                        |pipe| {
                                            identity.verify_peer(pipe.as_handle(), PipePeer::Client)
                                                && identity.verify_pipe_dacl(pipe.as_handle())
                                                && identity
                                                    .verify_last_client_writer(pipe.as_handle())
                                        },
                                    )
                                    .await;
                                    if replied {
                                        // DisconnectNamedPipe discards unread
                                        // response bytes. Give the one-request
                                        // client a bounded chance to read and
                                        // close; never process a second frame.
                                        use tokio::io::AsyncReadExt;
                                        let mut unexpected = [0u8; 1];
                                        tokio::select! {
                                            _ = cancel_bg.cancelled() => {},
                                            _ = tokio::time::timeout(
                                                WINDOWS_PIPE_FRAME_IO_TIMEOUT,
                                                server.read(&mut unexpected),
                                            ) => {},
                                        }
                                    }
                                }
                                if server.disconnect().is_err() {
                                    break;
                                }
                            }
                            Ok(Err(_)) => break,
                            Err(_) => {} // check freeze/cancellation without dropping the pipe
                        }
                    }
                    remove_owned_pipe_discovery(&record_bg, &instance_bg);
                });
            })
            .map_err(|e| e.to_string())?;

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            failure => {
                cancel.cancel();
                drop(ready_rx);
                let _ = handle.join();
                remove_owned_pipe_discovery(&record, &instance_id);
                return Err(match failure {
                    Ok(Err(e)) => e,
                    _ => "named pipe listener failed to initialize".into(),
                });
            }
        }

        Ok(Self {
            cancel,
            handle: std::sync::Mutex::new(Some(handle)),
            record,
            endpoint: PathBuf::from(pipe_name),
            instance_id,
        })
    }

    pub fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    pub fn stop(&self) {
        self.cancel.cancel();
        remove_owned_pipe_discovery(&self.record, &self.instance_id);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(h) = guard.take() {
                // Bounded wait: cancellation aborts in-flight connect/read/write within <=150ms.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while !h.is_finished() && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                if h.is_finished() {
                    let _ = h.join();
                }
            }
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsPipeListener {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
#[repr(C)]
struct WinSecurityAttributes {
    n_length: u32,
    lp_security_descriptor: *mut core::ffi::c_void,
    b_inherit_handle: i32,
}

#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string_security_descriptor: *const u16,
        string_sd_revision: u32,
        security_descriptor: *mut *mut core::ffi::c_void,
        security_descriptor_size: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

#[cfg(windows)]
fn create_owner_only_pipe(
    opts: &tokio::net::windows::named_pipe::ServerOptions,
    pipe_name: &str,
    sddl: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    let sddl_wide: Vec<u16> = OsStr::new(sddl)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut sd: *mut core::ffi::c_void = std::ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_wide.as_ptr(),
            1, // SDDL_REVISION_1
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let mut sa = WinSecurityAttributes {
        n_length: std::mem::size_of::<WinSecurityAttributes>() as u32,
        lp_security_descriptor: sd,
        b_inherit_handle: 0,
    };
    let res = unsafe {
        opts.create_with_security_attributes_raw(
            pipe_name,
            (&mut sa as *mut WinSecurityAttributes).cast(),
        )
    };
    unsafe {
        LocalFree(sd);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::PrincipalRole;
    use crate::orchestration::store::now_ms;
    use serde_json::json;
    use std::sync::Arc;

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires hosted Windows named-pipe execution"]
    async fn native_pipe_publishes_only_live_endpoint_and_reuses_first_instance() {
        use std::os::windows::io::AsHandle;
        use taomni_profile_locks::windows_identity::{LogonIdentity, PipePeer};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
        let identity = LogonIdentity::current().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        taomni_profile_locks::windows_private_files::create_private_directory(&profile).unwrap();
        let svc = Arc::new(OrchestrationService::open_persistent(&profile, "native-win").unwrap());
        let name = windows_pipe_name(&profile, svc.instance_id());
        // First-instance collision must not publish a usable discovery record.
        let occupied = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        assert!(WindowsPipeListener::start(&svc).is_err());
        assert!(!profile.join("orchestration.discovery.json").exists());
        drop(occupied);
        // A same-user server with a deliberately broad ACL is not trusted by
        // the CLI even though its OS token and session are correct.
        let test_sddl = identity.pipe_sddl().replace("GRGW", "GA");
        let broad = create_owner_only_pipe(
            ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1),
            &name,
            &test_sddl,
        )
        .unwrap();
        let broad_client = ClientOptions::new().open(&name).unwrap();
        assert!(identity.verify_peer(broad_client.as_handle(), PipePeer::Server));
        assert!(!identity.verify_pipe_dacl(broad_client.as_handle()));
        drop(broad_client);
        drop(broad);

        let discovery = profile.join("orchestration.discovery.json");
        let linked = profile.join("linked-discovery.json");
        taomni_profile_locks::windows_private_files::write_private_atomic(
            &discovery,
            b"existing fixture",
            false,
        )
        .unwrap();
        std::fs::hard_link(&discovery, &linked).unwrap();
        assert!(WindowsPipeListener::start(&svc).is_err());
        assert_eq!(std::fs::read(&linked).unwrap(), b"existing fixture");
        assert!(ClientOptions::new().open(&name).is_err());
        std::fs::remove_file(&linked).unwrap();
        std::fs::remove_file(&discovery).unwrap();

        let listener = WindowsPipeListener::start(&svc).unwrap();
        let record = taomni_profile_locks::windows_private_files::read_private(
            &profile.join("orchestration.discovery.json"),
            16 * 1024,
        )
        .unwrap();
        let discovered: DiscoveryRecord = serde_json::from_slice(&record).unwrap();
        assert_eq!(discovered.endpoint, name);
        for request_id in ["one", "two", "three"] {
            // Leave the listener idle for longer than its prior polling loop.
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            assert!(
                ServerOptions::new()
                    .first_pipe_instance(true)
                    .create(&name)
                    .is_err()
            );
            // A second server instance must be impossible even without
            // first-instance checking (the same user could otherwise race).
            assert!(ServerOptions::new().create(&name).is_err());
            let mut client = ClientOptions::new().open(&name).unwrap();
            assert!(identity.verify_peer(client.as_handle(), PipePeer::Server));
            assert!(identity.verify_pipe_dacl(client.as_handle()));
            let frame = json!({
                "handshake": {"protocol": ORCHESTRATION_PROTOCOL_V1, "generation": svc.generation(),
                    "instanceId": svc.instance_id(), "capabilities": []},
                "request": {"requestId":request_id,"command":"settings.get","params":{},
                    "protocol":ORCHESTRATION_PROTOCOL_V1},
                "proof": {"requestId":request_id,"command":"settings.get", "generation":svc.generation(),
                    "argsHash":hex::encode(Sha256::digest(b"{}"))},
            });
            let bytes = serde_json::to_vec(&frame).unwrap();
            let reply: Value = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                client
                    .write_all(&(bytes.len() as u32).to_be_bytes())
                    .await
                    .unwrap();
                client.write_all(&bytes).await.unwrap();
                let length = client.read_u32().await.unwrap() as usize;
                assert!((1..=MAX_IPC_FRAME_BYTES).contains(&length));
                let mut bytes = vec![0; length];
                client.read_exact(&mut bytes).await.unwrap();
                serde_json::from_slice(&bytes).unwrap()
            })
            .await
            .unwrap();
            assert_eq!(reply["requestId"], request_id);
            assert_eq!(reply["error"]["code"], "UNAUTHORIZED");
            drop(client);
        }
        // Same process and session but anonymous writer. A process-token-
        // only check would accept the frame; token identification must reject it.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let mut client = ClientOptions::new()
            .security_qos_flags(0)
            .open(&name)
            .unwrap();
        let frame = json!({
            "handshake": {"protocol": ORCHESTRATION_PROTOCOL_V1, "generation": svc.generation(),
                "instanceId":svc.instance_id(), "capabilities":[]},
            "request":{"requestId":"anonymous-writer","command":"settings.get","params":{},
                "protocol":ORCHESTRATION_PROTOCOL_V1},
            "proof":{"requestId":"anonymous-writer","command":"settings.get","generation":svc.generation(),
                "argsHash":hex::encode(Sha256::digest(b"{}"))}
        });
        let bytes = serde_json::to_vec(&frame).unwrap();
        client
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .await
            .unwrap();
        client.write_all(&bytes).await.unwrap();
        let rejected = tokio::time::timeout(std::time::Duration::from_secs(5), client.read_u32())
            .await
            .expect("anonymous writer must be disconnected");
        assert!(
            rejected.is_err(),
            "unidentified writer received an application response"
        );
        drop(client);
        listener.stop();
        assert!(!profile.join("orchestration.discovery.json").exists());
        assert!(ClientOptions::new().open(&name).is_err());
    }

    #[test]
    fn windows_pipe_discovery_naming_and_envelope_roundtrip_work_portably() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let profile = {
            let path = dir.path().join("profile");
            taomni_profile_locks::windows_private_files::create_private_directory(&path).unwrap();
            path
        };
        #[cfg(not(windows))]
        let profile = dir.path().to_path_buf();
        let svc = Arc::new(OrchestrationService::open_persistent(&profile, "gen-win").unwrap());
        let pipe = windows_pipe_name(&profile, svc.instance_id());
        assert!(pipe.starts_with(r"\\.\pipe\taomni-orch-"));

        let disc = write_named_pipe_discovery(&profile, svc.generation(), svc.instance_id(), &pipe)
            .unwrap();
        let parsed: DiscoveryRecord =
            serde_json::from_str(&std::fs::read_to_string(&disc).unwrap()).unwrap();
        assert_eq!(parsed.transport, "named_pipe");
        assert_eq!(parsed.endpoint, pipe);

        let mut svc_lease_fail = svc.leases.issue(
            "human:win",
            PrincipalRole::Human,
            svc.generation(),
            svc.instance_id(),
            None,
            None,
            1,
            "cli",
            now_ms(),
        );
        assert!(svc_lease_fail.is_err());
        let _ = &mut svc_lease_fail;

        let human =
            crate::orchestration::contract::AuthenticatedPrincipal::desktop_human("main", now_ms());
        let run = svc.execute(
            &human,
            crate::orchestration::contract::OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "win-run".into(),
                command: "run.create".into(),
                params: json!({
                    "projectId": "p",
                    "baseRef": "main",
                    "objective": "win pipe test",
                    "leadAgent": "Claude Code"
                }),
            },
        );
        let run_id = run.result.unwrap()["runId"].as_str().unwrap().to_string();
        let task = svc.execute(
            &human,
            crate::orchestration::contract::OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "win-task".into(),
                command: "task.create".into(),
                params: json!({
                    "runId": run_id,
                    "title": "t",
                    "agentId": "Claude Code",
                    "requestedScope": ["worktree:read"]
                }),
            },
        );
        assert!(task.ok);
        let claim = svc
            .with_store(|s| s.claim_next(now_ms()).map_err(|e| format!("{e:?}")))
            .unwrap()
            .unwrap();
        svc.with_store(|s| {
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())
                .map_err(|e| format!("{e:?}"))
        })
        .unwrap();

        let lease = svc
            .leases
            .issue(
                "worker:win",
                PrincipalRole::Worker,
                svc.generation(),
                svc.instance_id(),
                Some(run_id),
                Some(claim.dispatch_id),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let params = json!({});
        let req = json!({
            "protocol": ORCHESTRATION_PROTOCOL_V1,
            "requestId": "win-req-1",
            "command": "settings.get",
            "params": params
        });
        let frame = json!({
            "handshake": {
                "protocol": ORCHESTRATION_PROTOCOL_V1,
                "capabilities": [],
                "generation": svc.generation(),
                "instanceId": svc.instance_id(),
                "leaseToken": lease.token
            },
            "request": req,
            "proof": {
                "requestId": "win-req-1",
                "generation": svc.generation(),
                "command": "settings.get",
                "argsHash": hex::encode(Sha256::digest(params.to_string().as_bytes()))
            }
        });
        let out = process_ipc_frame_bytes(&svc, &serde_json::to_vec(&frame).unwrap()).unwrap();
        let resp: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            resp["ok"], true,
            "expected valid CLI frame to succeed: {resp}"
        );

        // Remove discovery cleanly only when owned by same instance_id.
        remove_owned_pipe_discovery(&disc, "other-instance");
        assert!(disc.exists());
        remove_owned_pipe_discovery(&disc, svc.instance_id());
        assert!(!disc.exists());
    }

    #[tokio::test]
    async fn framed_stream_rejects_unverified_writer_before_ipc() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let svc =
            Arc::new(OrchestrationService::open_persistent(dir.path(), "writer-check").unwrap());
        let (mut client, mut server) = tokio::io::duplex(4096);
        let frame = json!({
            "handshake": {"protocol": ORCHESTRATION_PROTOCOL_V1, "generation": svc.generation(),
                "instanceId":svc.instance_id(), "capabilities":[]},
            "request":{"requestId":"verify-writer","command":"settings.get","params":{},
                "protocol":ORCHESTRATION_PROTOCOL_V1},
            "proof":{"requestId":"verify-writer","command":"settings.get","generation":svc.generation(),
                "argsHash":hex::encode(Sha256::digest(b"{}"))}
        });
        let bytes = serde_json::to_vec(&frame).unwrap();
        client
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .await
            .unwrap();
        client.write_all(&bytes).await.unwrap();
        let checked = std::cell::Cell::new(false);
        let replied = handle_framed_stream_checked(
            &svc,
            &mut server,
            &tokio_util::sync::CancellationToken::new(),
            std::time::Duration::from_secs(1),
            |_| {
                checked.set(true);
                false
            },
        )
        .await;
        assert!(checked.get());
        assert!(!replied);
        drop(server);
        let mut buf = Vec::new();
        client.read_to_end(&mut buf).await.unwrap();
        assert!(buf.is_empty());
    }

    #[tokio::test]
    async fn r3_14_framed_stream_aborts_half_frame_on_timeout_and_cancels_cleanly_on_shutdown() {
        use tokio::io::AsyncWriteExt;
        let dir = tempfile::tempdir().unwrap();
        let svc =
            Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-win-io").unwrap());
        let cancel = tokio_util::sync::CancellationToken::new();

        // 1. Half-frame header followed by stalled client times out cleanly without hanging!
        let (mut client, mut server) = tokio::io::duplex(64);
        client.write_all(&[0, 0, 0, 100, b'{']).await.unwrap();
        let started = std::time::Instant::now();
        let ok = handle_framed_stream_with_cancel(
            &svc,
            &mut server,
            &cancel,
            std::time::Duration::from_millis(40),
        )
        .await;
        assert!(!ok);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        drop(client);

        // 2. Shutdown cancellation interrupts an idle connected client immediately!
        let (_client2, mut server2) = tokio::io::duplex(64);
        let cancel2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            cancel2.cancel();
        });
        let started2 = std::time::Instant::now();
        let ok2 = handle_framed_stream_with_cancel(
            &svc,
            &mut server2,
            &cancel,
            std::time::Duration::from_secs(30),
        )
        .await;
        assert!(!ok2);
        assert!(started2.elapsed() < std::time::Duration::from_secs(1));
    }
}
