//! A discovery record is a routing hint, not authority. Reject unsafe local
//! objects and out-of-platform transports before sending any lease bytes.

use super::{DiscoveryFile, PROTOCOL_V1, RequestProof};
#[cfg(windows)]
use std::fs::File;
use std::fs::{Metadata, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

const MAX_DISCOVERY_BYTES: u64 = 16 * 1024;

fn regular_record(meta: &Metadata) -> bool {
    if !meta.is_file() || meta.len() > MAX_DISCOVERY_BYTES {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 || meta.nlink() != 1
        {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
}

pub(super) fn read_discovery(path: &Path) -> io::Result<String> {
    let named = path.symlink_metadata()?;
    if !regular_record(&named) {
        return Err(io::Error::other("unsafe discovery file"));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !regular_record(&opened) {
        return Err(io::Error::other("unsafe discovery file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
            return Err(io::Error::other("discovery changed"));
        }
    }
    let mut raw = String::new();
    file.take(MAX_DISCOVERY_BYTES + 1)
        .read_to_string(&mut raw)?;
    if raw.len() as u64 > MAX_DISCOVERY_BYTES {
        return Err(io::Error::other("discovery exceeds limit"));
    }
    Ok(raw)
}

#[cfg(any(windows, test))]
fn valid_pipe_name(endpoint: &str, instance: &str) -> bool {
    let Some(tail) = endpoint.strip_prefix(r"\\.\pipe\taomni-orch-") else {
        return false;
    };
    let Some((hash, suffix)) = tail.split_once('-') else {
        return false;
    };
    let expected: String = instance
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(32)
        .collect();
    hash.len() == 16
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && !expected.is_empty()
        && suffix == expected
}

pub(super) fn validate_discovery(record: &DiscoveryFile) -> Result<(), String> {
    if record.protocol != PROTOCOL_V1
        || record.generation.is_empty()
        || record.instance_id.is_empty()
    {
        return Err("incompatible runtime discovery".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let socket = Path::new(&record.endpoint);
        if record.transport != "uds"
            || !socket.is_absolute()
            || !socket.symlink_metadata().is_ok_and(|m| {
                m.file_type().is_socket()
                    && m.uid() == unsafe { libc::geteuid() }
                    && m.mode() & 0o077 == 0
            })
        {
            return Err("runtime socket is not private and local".into());
        }
    }
    #[cfg(windows)]
    if record.transport != "named_pipe" || !valid_pipe_name(&record.endpoint, &record.instance_id) {
        return Err("runtime named pipe is not instance-scoped and local".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn verify_peer(stream: &std::os::unix::net::UnixStream) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if result != 0
        || len as usize != std::mem::size_of_val(&cred)
        || cred.uid != unsafe { libc::geteuid() }
    {
        return Err("unable to verify runtime peer user".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn verify_peer(stream: &std::os::unix::net::UnixStream) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid) = (u32::MAX, u32::MAX);
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0
        || uid != unsafe { libc::geteuid() }
    {
        return Err("unable to verify runtime peer user".into());
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn verify_peer(pipe: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetNamedPipeServerSessionId(pipe: *mut core::ffi::c_void, session: *mut u32) -> i32;
        fn GetCurrentProcessId() -> u32;
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    }
    let (mut remote, mut own) = (0, 0);
    if unsafe {
        GetNamedPipeServerSessionId(pipe.as_raw_handle(), &mut remote) == 0
            || ProcessIdToSessionId(GetCurrentProcessId(), &mut own) == 0
            || own != remote
    } {
        return Err("unable to verify runtime logon session".into());
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn persist_private_proof(proof: &RequestProof) {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    let uid = unsafe { libc::geteuid() };
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("taomni-cli-proofs-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&base) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return,
    }
    if !base
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0)
    {
        return;
    }
    let id = &proof.request_id;
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return;
    }
    // Do not overwrite or chmod an existing path, including a prior proof.
    if let Ok(mut file) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(base.join(format!("{id}.json")))
    {
        if let Ok(bytes) = serde_json::to_vec(proof) {
            let _ = file.write_all(&bytes);
        }
    }
}

#[cfg(windows)]
pub(super) fn persist_private_proof(_: &RequestProof) {
    // No on-disk client proof is used for receipt authorization yet. Avoid
    // the old best-effort shared temp file until a private ACL store is proven.
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pipe_routing_rejects_remote_arbitrary_and_wrong_instance_endpoints() {
        let valid = r"\\.\pipe\taomni-orch-0123456789abcdef-inst-abc";
        assert!(valid_pipe_name(valid, "inst-abc"));
        assert!(!valid_pipe_name(valid, "inst-other"));
        assert!(!valid_pipe_name(
            r"\\server\pipe\taomni-orch-0123456789abcdef-inst-abc",
            "inst-abc"
        ));
        assert!(!valid_pipe_name(r"C:\not-a-pipe", "inst-abc"));
    }

    #[cfg(unix)]
    #[test]
    fn cli_rejects_links_shared_discovery_and_non_socket_routes() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("taomni-cli-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let record = dir.join("record");
        std::fs::write(&record, "text").unwrap();
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_discovery(&record).unwrap(), "text");
        symlink(&record, dir.join("link")).unwrap();
        assert!(read_discovery(&dir.join("link")).is_err());
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(read_discovery(&record).is_err());
        let route = DiscoveryFile {
            protocol: PROTOCOL_V1.into(),
            generation: "g".into(),
            instance_id: "inst-1".into(),
            endpoint: record.display().to_string(),
            transport: "uds".into(),
        };
        assert!(validate_discovery(&route).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
