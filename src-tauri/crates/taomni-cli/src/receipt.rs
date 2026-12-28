//! A retry is a receipt query. Never fall back to normal execution if
//! storage, request binding or runtime identity cannot be verified.
use super::{RequestProof, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MAX: usize = 4096;
const DAY: u64 = 86400;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    binding: RequestProof,
    secret: String,
    created: u64,
}

pub(super) fn request_id(args: &[String]) -> Option<(String, bool)> {
    let mut selected = None;
    for (i, arg) in args.iter().enumerate() {
        if arg.starts_with("--retry-request=") || arg.starts_with("--request-id=") {
            return None;
        }
        if arg != "--retry-request" && arg != "--request-id" {
            continue;
        }
        let id = args.get(i + 1)?;
        if selected.is_some()
            || id.is_empty()
            || id.len() > 128
            || id.starts_with("--")
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
        {
            return None;
        }
        selected = Some((id.clone(), arg == "--retry-request"));
    }
    Some(selected.unwrap_or_else(|| (Uuid::new_v4().to_string(), false)))
}

fn invalid() -> io::Error {
    io::Error::other("private receipt unavailable")
}

#[cfg(unix)]
fn root_path() -> io::Result<PathBuf> {
    let uid = unsafe { libc::geteuid() };
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if !base.is_absolute() {
        return Err(invalid());
    }
    let path = base
        .canonicalize()?
        .join(format!("taomni-cli-proofs-{uid}"));
    Ok(path)
}

#[cfg(unix)]
fn ensure_private_dir(path: PathBuf) -> io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    check_dir(&path)?;
    Ok(path)
}

#[cfg(unix)]
fn check_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::geteuid() };
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(windows)]
fn root_path() -> io::Result<PathBuf> {
    let path = std::env::temp_dir().join("taomni-cli-proofs");
    Ok(path)
}

#[cfg(windows)]
fn ensure_private_dir(path: PathBuf) -> io::Result<PathBuf> {
    if !path.try_exists()? {
        match taomni_profile_locks::windows_private_files::create_private_directory(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => result?,
        }
    }
    check_dir(&path)?;
    Ok(path)
}

#[cfg(windows)]
fn check_dir(path: &Path) -> io::Result<()> {
    taomni_profile_locks::windows_private_files::verify_private_directory(path)
}

#[cfg(unix)]
fn create(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

#[cfg(windows)]
fn create(path: &Path, data: &[u8]) -> io::Result<()> {
    taomni_profile_locks::windows_private_files::write_private_atomic(path, data, false)
}

#[cfg(unix)]
fn load(path: &Path) -> io::Result<Vec<u8>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    load_handle(&file)
}

#[cfg(unix)]
fn load_handle(file: &std::fs::File) -> io::Result<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.nlink() != 1
        || meta.mode() & 0o077 != 0
        || meta.len() > MAX as u64
    {
        return Err(invalid());
    }
    let mut data = Vec::new();
    file.take(MAX as u64 + 1).read_to_end(&mut data)?;
    if data.len() > MAX {
        return Err(invalid());
    }
    Ok(data)
}

#[cfg(windows)]
fn load(path: &Path) -> io::Result<Vec<u8>> {
    taomni_profile_locks::windows_private_files::read_private(path, MAX)
}

#[path = "receipt_expiry.rs"]
mod expiry;
#[path = "receipt_maintenance.rs"]
pub(super) mod maintenance;

fn proof_name(proof: &RequestProof) -> String {
    let digest =
        sha256_hex(&json!([proof.instance_id, proof.generation, proof.request_id]).to_string());
    format!("{digest}.json")
}

fn query_frame(
    proof: &RequestProof,
    record: Record,
    mut handshake: Value,
    now: u64,
) -> io::Result<Value> {
    if record.binding != *proof
        || now < record.created
        || now - record.created >= DAY
        || record.secret.len() != 64
        || !record.secret.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid());
    }
    handshake
        .as_object_mut()
        .ok_or_else(invalid)?
        .remove("leaseToken");
    Ok(json!({"handshake":handshake,"receiptQuery":{"binding":proof,"secret":record.secret}}))
}

pub(super) fn prepare(proof: &RequestProof, mut frame: Value, query: bool) -> io::Result<Value> {
    let name = proof_name(proof);
    let root = ensure_private_dir(root_path()?)?;
    let legacy = root.join(&name);
    let bucket = ensure_private_dir(root.join(&name[..2]))?;
    let file = bucket.join(&name);
    // Never replace an earlier flat-layout record, even when it is invalid.
    let legacy_exists = match legacy.symlink_metadata() {
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if legacy_exists && (!query || file.try_exists()?) {
        return Err(invalid());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| invalid())?
        .as_secs();
    if query {
        let record = serde_json::from_slice(&load(if legacy_exists { &legacy } else { &file })?)?;
        return query_frame(proof, record, frame["handshake"].take(), now);
    }
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    frame["receiptVerifier"] = json!(sha256_hex(&secret));
    let bytes = serde_json::to_vec(&Record {
        binding: proof.clone(),
        secret,
        created: now,
    })?;
    if bytes.len() > MAX {
        return Err(invalid());
    }
    create(&file, &bytes)?;
    expiry::collect(&bucket, &name, now);
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r66_receipt_only_frame_never_replays_arguments_or_lease() {
        let mut proof = RequestProof {
            instance_id: "i".into(),
            generation: "g".into(),
            request_id: "req".into(),
            command: "question.ask".into(),
            args_hash: "digest".into(),
        };
        let record = Record {
            binding: proof.clone(),
            secret: "a".repeat(64),
            created: 1,
        };
        let bytes = serde_json::to_vec(&record).unwrap();
        let query = |p: &RequestProof, now| {
            query_frame(
                p,
                serde_json::from_slice(&bytes).unwrap(),
                json!({"leaseToken":"unused"}),
                now,
            )
        };
        let frame = query(&proof, DAY).unwrap();
        assert!(frame.get("request").is_none());
        assert!(frame["handshake"].get("leaseToken").is_none());
        assert!(query(&proof, DAY + 1).is_err());
        assert!(query(&proof, 0).is_err());
        proof.args_hash = "changed".into();
        assert!(query(&proof, 2).is_err());
    }

    #[test]
    fn r66_malformed_retry_cannot_generate_a_new_request() {
        for args in [
            "--retry-request",
            "--retry-request --json",
            "--retry-request=a",
            "--retry-request a --request-id b",
            "--request-id a --request-id b",
        ] {
            assert!(
                request_id(
                    &args
                        .split_whitespace()
                        .map(String::from)
                        .collect::<Vec<_>>()
                )
                .is_none()
            );
        }
        assert_eq!(
            request_id(&["--retry-request".into(), "q1".into()]),
            Some(("q1".into(), true))
        );
    }
}
