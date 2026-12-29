//! Offline, pinned WASI program. Only the signed app's helper starts as
//! native code. Do not release the module until checking this live process.
use super::*;
use sha2::{Digest, Sha256};
use std::io;
use tempfile::TempDir;

pub(super) const MODE: &str = "--taomni-acp-wasi-v1";
pub const READY: &[u8] = b"taomni.offline-text.ready.v1\n";
pub(super) const WORKSPACE_MODE: &str = "--taomni-acp-wasi-workspace-v1";
const WORKSPACE_READY: &[u8] = b"taomni.offline-workspace.ready.v1\n";
pub const START: &[u8] = MARKER;
const LIMIT: u64 = 16 * 1024 * 1024;

fn refused(_: ()) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "offline ACP isolation unavailable",
    )
}

fn executable(cli: &Path, expected: &str) -> Result<()> {
    let main = std::env::current_exe().map_err(|_| ())?;
    require(main.parent().is_some_and(|p| p.join("taomni-cli") == cli))?;
    let mut file = pin(cli)?;
    let size = file.metadata().map_err(|_| ())?.len();
    require((1..=128 * 1024 * 1024).contains(&size))?;
    let mut sha = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut seen = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| ())?;
        if n == 0 {
            break;
        }
        seen += n as u64;
        require(seen <= size)?;
        sha.update(&buf[..n]);
    }
    require(seen == size && hex::encode(sha.finalize()) == expected)?;
    unchanged(cli, &file)
}

fn module(path: &Path, digest: &str) -> Result<Vec<u8>> {
    require(
        path.is_absolute()
            && path.extension() == Some(OsStr::new("wasm"))
            && path.canonicalize().map_err(|_| ())? == path,
    )?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| ())?;
    let info = file.metadata().map_err(|_| ())?;
    require(
        info.is_file()
            && info.nlink() == 1
            && info.mode() & 0o6022 == 0
            && (1..=LIMIT).contains(&info.len())
            && (info.uid() == 0 || info.uid() == unsafe { libc::geteuid() }),
    )?;
    let mut bytes = Vec::with_capacity(info.len() as usize);
    (&file)
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    let hash = Sha256::digest(&bytes);
    require(
        bytes.len() as u64 == info.len()
            && bytes.starts_with(b"\0asm\x01\0\0\0")
            && hex::encode(hash) == digest,
    )?;
    unchanged(path, &file)?;
    let mut wire = Vec::with_capacity(bytes.len() + 36);
    wire.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    wire.extend_from_slice(&hash);
    wire.extend_from_slice(&bytes);
    Ok(wire)
}

pub struct Plan {
    workspace: bool,
    path: PathBuf,
    executable: File,
    temp: TempDir,
    sealed: PathBuf,
    listener: TcpListener,
    wire: Vec<u8>,
}

impl Plan {
    pub fn prepare(
        cli: &Path,
        cli_sha256: &str,
        program: &Path,
        worker_sha256: &str,
    ) -> io::Result<Self> {
        Self::checked(cli, cli_sha256, program, worker_sha256).map_err(refused)
    }

    pub fn prepare_workspace(
        cli: &Path,
        cli_sha256: &str,
        program: &Path,
        worker_sha256: &str,
    ) -> io::Result<Self> {
        let mut plan = Self::prepare(cli, cli_sha256, program, worker_sha256)?;
        plan.workspace = true;
        Ok(plan)
    }

    pub fn ready(&self) -> &'static [u8] {
        if self.workspace {
            WORKSPACE_READY
        } else {
            READY
        }
    }

    fn checked(cli: &Path, cli_sha256: &str, program: &Path, worker_sha256: &str) -> Result<Self> {
        executable(cli, cli_sha256)?;
        let wire = module(program, worker_sha256)?;
        let path = helper()?;
        let executable = pin(&path)?;
        signing::paired(&path)?;
        let temp = tempfile::Builder::new()
            .prefix("taomni-sandbox-")
            .tempdir()
            .map_err(|_| ())?;
        let sealed = temp.path().canonicalize().map_err(|_| ())?.join(SEALED);
        std::fs::write(&sealed, MARKER).map_err(|_| ())?;
        require(std::fs::read(&sealed).map_err(|_| ())? == MARKER)?;
        let listener = host_listener()?;
        Ok(Self {
            workspace: false,
            path,
            executable,
            temp,
            sealed,
            listener,
            wire,
        })
    }

    /// The core adds its process group and parent-death watchdog.
    pub fn command(&self) -> io::Result<Command> {
        unchanged(&self.path, &self.executable).map_err(refused)?;
        let port = self.listener.local_addr()?.port();
        let mut cmd = Command::new(&self.path);
        cmd.env_clear()
            .current_dir("/")
            .arg(if self.workspace { WORKSPACE_MODE } else { MODE })
            .arg(&self.sealed)
            .arg(port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(cmd)
    }

    pub fn release(self, pid: u32, ready: &[u8]) -> io::Result<Vec<u8>> {
        if ready != self.ready()
            || !self
                .listener
                .accept()
                .is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
            || std::fs::read(&self.sealed)? != MARKER
        {
            return Err(refused(()));
        }
        unchanged(&self.path, &self.executable).map_err(refused)?;
        signing::running(pid, &self.path).map_err(refused)?;
        self.temp.close()?;
        Ok(self.wire)
    }
}

pub fn running(pid: u32) -> bool {
    helper().and_then(|p| signing::running(pid, &p)).is_ok()
}

#[cfg(feature = "mac-helper")]
pub(super) fn serve(workspace: bool) -> Result<u8> {
    use std::io::Write;
    signing::desktop_parent()?;
    let bits = run_child(if workspace { WORKSPACE_MODE } else { MODE })?;
    require(bits == super::super::encode(true, true, true, true))?;
    {
        let mut out = io::stdout().lock();
        out.write_all(if workspace { WORKSPACE_READY } else { READY })
            .and_then(|_| out.flush())
            .map_err(|_| ())?;
    }
    let mut header = [0u8; 36];
    io::stdin().read_exact(&mut header).map_err(|_| ())?;
    let size = u32::from_le_bytes(header[..4].try_into().map_err(|_| ())?);
    require((1..=LIMIT).contains(&(size as u64)))?;
    let mut program = vec![0u8; size as usize];
    io::stdin().read_exact(&mut program).map_err(|_| ())?;
    require(Sha256::digest(&program)[..] == header[4..])?;
    signing::desktop_parent()?;
    if workspace {
        crate::wasi_text::serve_workspace(&program)
    } else {
        crate::wasi_text::serve(&program)
    }
    .map_err(|_| ())?;
    Ok(0)
}
