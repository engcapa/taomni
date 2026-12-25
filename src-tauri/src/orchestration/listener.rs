//! Private Unix domain socket listener. One bounded frame per connection, no self-asserted authority.
use super::contract::{
    ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationError, OrchestrationResponse,
};
use super::ipc::{
    DiscoveryRecord, MAX_IPC_FRAME_BYTES, ProxyLeaseRegistry, handle_ipc_envelope,
    verify_unix_peer_uid,
};
use super::service::OrchestrationService;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

pub(crate) struct Listener {
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    record: PathBuf,
    endpoint: PathBuf,
    instance_id: String,
}

impl Listener {
    pub fn start(service: &Arc<OrchestrationService>) -> Result<Self, String> {
        if service.is_frozen() {
            return Err("orchestration service is frozen".into());
        }
        let root = service.data_dir().ok_or("no profile")?;
        let directory = tempfile::Builder::new()
            .prefix("taomni-")
            .tempdir_in("/tmp")
            .map_err(|e| e.to_string())?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        let path = directory.path().join("fleet.sock");
        let listener = UnixListener::bind(&path).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let record = root.join("orchestration.discovery.json");
        let instance_id = service.instance_id().to_owned();
        let mut tmp = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
        serde_json::to_writer(
            &mut tmp,
            &DiscoveryRecord {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                generation: service.generation().into(),
                instance_id: instance_id.clone(),
                endpoint: path.to_string_lossy().into_owned(),
                transport: "uds".into(),
            },
        )
        .map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let weak = Arc::downgrade(service);
        let endpoint = path.clone();
        let handle = std::thread::Builder::new()
            .name("fleet-ipc".into())
            .spawn(move || {
                let _keep = directory;
                while !stopped.load(Ordering::Acquire) {
                    let Some(service) = weak.upgrade() else { break };
                    if service.is_frozen() {
                        break;
                    }
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = handle_stream(stream, &service, &service.leases);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(60))
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        if let Err(e) = tmp.persist(&record) {
            stop.store(true, Ordering::Release);
            let _ = handle.join();
            return Err(e.to_string());
        }
        Ok(Self {
            stop,
            handle: Mutex::new(Some(handle)),
            record,
            endpoint,
            instance_id,
        })
    }

    pub fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
                remove_owned_discovery(&self.record, &self.instance_id);
            }
        }
    }
}

fn remove_owned_discovery(record: &Path, instance_id: &str) {
    let owned = std::fs::read_to_string(record)
        .ok()
        .and_then(|raw| serde_json::from_str::<DiscoveryRecord>(&raw).ok())
        .is_some_and(|parsed| parsed.instance_id == instance_id);
    if owned {
        let _ = std::fs::remove_file(record);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_stream(
    mut stream: UnixStream,
    service: &Arc<OrchestrationService>,
    leases: &ProxyLeaseRegistry,
) -> std::io::Result<()> {
    if verify_unix_peer_uid(&stream).is_err() {
        return Ok(());
    }
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if !(1..=MAX_IPC_FRAME_BYTES).contains(&size) {
        return Ok(());
    }
    let mut bytes = zeroize::Zeroizing::new(vec![0; size]);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let mut offset = 0;
    while offset < size {
        if std::time::Instant::now() >= deadline {
            return Ok(());
        }
        let n = stream.read(&mut bytes[offset..])?;
        if n == 0 {
            return Ok(());
        }
        offset += n;
    }
    let Ok(frame) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(());
    };
    let proof = &frame["proof"];
    let req = &frame["request"];
    let hs_gen = &frame["handshake"]["generation"];
    let valid = proof["requestId"] == req["requestId"]
        && proof["generation"] == *hs_gen
        && proof["command"] == req["command"]
        && proof["argsHash"] == hex::encode(Sha256::digest(req["params"].to_string().as_bytes()));
    let response = if valid {
        handle_ipc_envelope(service, leases, &frame, "cli")
    } else {
        OrchestrationResponse::failure(
            req["requestId"].as_str().unwrap_or("unknown"),
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidEnvelope"),
            None,
        )
    };
    let body = serde_json::to_vec(&response)?;
    if body.len() <= MAX_IPC_FRAME_BYTES {
        stream.write_all(&(body.len() as u32).to_be_bytes())?;
        stream.write_all(&body)?;
    }
    Ok(())
}
