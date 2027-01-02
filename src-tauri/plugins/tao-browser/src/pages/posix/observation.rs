//! Bounded evidence for the signed com.taomni.app.qa comparison only.
//! No URL, stdout, launch grant, role arguments, path, identity, page data,
//! device samples, or raw CEF diagnostic line is kept. The runner observes
//! process ownership and the signed inventory independently.
use crate::pages::contexts::directory;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    process::ChildStderr,
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Observation {
    output: Option<PathBuf>,
    binding: String,
    stream: Option<ChildStderr>,
    partial: Vec<u8>,
    notices: BTreeSet<&'static str>,
    phase: &'static str,
}

impl Observation {
    pub fn create(data: &Path) -> io::Result<Self> {
        if cfg!(feature = "posix-cef-release")
            && data.ends_with("com.taomni.app/plugins/tao-browser/data")
        {
            return Ok(Self::default());
        }
        if !data.ends_with("com.taomni.app.qa/plugins/tao-browser/data") {
            return Err(super::failed());
        }
        let path = directory(data, ".qa-browser-metrics")?;
        if fs::read_dir(&path)?.take(256).count() >= 256 {
            return Err(io::Error::other("browser-evidence-full"));
        }
        Ok(Self {
            output: Some(path.join(format!("{}.json", Uuid::new_v4()))),
            phase: "entry",
            ..Self::default()
        })
    }

    pub fn bind(&mut self, base: &Path) -> io::Result<()> {
        let name = base
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(super::failed)?;
        let stat = base.metadata()?;
        let input = format!("{name}/{}/{}", stat.dev(), stat.ino());
        self.binding = format!("{:x}", Sha256::digest(input.as_bytes()));
        Ok(())
    }

    pub fn attach(&mut self, stderr: ChildStderr) -> io::Result<()> {
        let fd = stderr.as_raw_fd();
        // SAFETY: only the supervisor's reader becomes nonblocking. Neither
        // the engine's stderr nor its other two protocol pipes are modified.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        self.stream = Some(stderr);
        Ok(())
    }

    pub fn at(&mut self, stage: &'static str) {
        self.phase = stage;
        self.drain();
    }

    pub fn drain(&mut self) {
        let mut chunk = [0u8; 4096];
        for _ in 0..16 {
            let Some(input) = self.stream.as_mut() else {
                return;
            };
            let Ok(len) = input.read(&mut chunk) else {
                return;
            };
            if len == 0 {
                self.stream.take();
                return;
            }
            for &c in &chunk[..len] {
                if c == b'\n' {
                    if let Some(name) = notice(&self.partial) {
                        self.notices.insert(name);
                    }
                    self.partial.clear();
                } else if self.partial.len() < 512 {
                    self.partial.push(c);
                }
            }
        }
    }

    pub fn finish(
        mut self,
        diagnostic: bool,
        admitted: bool,
        reason: Option<&io::Error>,
        status: Option<i32>,
        retired: bool,
        evidence: Option<Value>,
    ) -> io::Result<()> {
        self.drain();
        #[cfg(all(target_os = "linux", not(feature = "posix-cef-release")))]
        retain_reap_hint(&mut self.notices, status, reason.is_some());
        if cfg!(feature = "posix-cef-release") && self.output.is_none() {
            return Ok(());
        }
        let record = json!({
            "schema": 1, "platform": super::system::PLATFORM, "phase": self.phase,
            "binding": self.binding,
            "diagnostic": diagnostic, "admitted": admitted, "failure": reason.map(category),
            "notices": self.notices, "exitCode": status, "retired": retired,
            "evidence": evidence,
        });
        let path = self.output.take().ok_or_else(super::failed)?;
        if !crate::pages::contexts::ordinary(path.parent().ok_or_else(super::failed)?) {
            return Err(super::failed());
        }
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        serde_json::to_writer(&file, &record)?;
        file.sync_all()
    }
}

fn category(error: &io::Error) -> String {
    let message = error.to_string();
    if message.starts_with("browser-")
        && message.len() < 80
        && message.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    {
        return message;
    }
    match error.kind() {
        io::ErrorKind::PermissionDenied => "permission-denied",
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "timeout",
        io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => "peer-ended",
        io::ErrorKind::NotFound => "object-missing",
        _ => "observer-error",
    }
    .to_owned()
}

// stderr is shared and cannot prove a role. A single fixed hint can only
// annotate an independently observed failure and never affects its verdict.
#[cfg(all(target_os = "linux", not(feature = "posix-cef-release")))]
fn retain_reap_hint(notices: &mut BTreeSet<&'static str>, status: Option<i32>, failed: bool) {
    let count = notices.iter().filter(|s| s.starts_with("reap-")).count();
    if status != Some(105) || !failed || count != 1 {
        notices.retain(|s| !s.starts_with("reap-"));
    }
}

fn notice(prefix: &[u8]) -> Option<&'static str> {
    #[cfg(all(target_os = "linux", not(feature = "posix-cef-release")))]
    match prefix {
        b"tao-reap:sigkill" => return Some("reap-sigkill"),
        b"tao-reap:signal" => return Some("reap-signal"),
        b"tao-reap:one" => return Some("reap-one"),
        b"tao-reap:nonzero" => return Some("reap-nonzero"),
        b"tao-reap:mismatch" => return Some("reap-mismatch"),
        _ => (),
    }
    let text = std::str::from_utf8(prefix).ok()?;
    [
        ("zygote_host_impl_linux.cc", "zygote-launch"),
        ("zygote_main_linux.cc", "zygote-startup"),
        ("zygote_linux.cc", "zygote-fork"),
        ("namespace_sandbox.cc", "namespace"),
        ("sandbox_linux.cc", "sandbox"),
        ("child_process_launcher", "child-launch"),
        ("security_state", "security-state"),
        ("broker_process.cc", "file-broker"),
        ("seccomp", "seccomp"),
        ("gpu_init.cc", "gpu-init"),
        ("gpu_process_host.cc", "gpu-process"),
        ("gpu_main.cc", "gpu-policy"),
        ("Network service crashed", "network-service"),
        ("FATAL:", "cef-fatal"),
        ("Failed to initialize", "initialization"),
        ("XOpenDisplay", "x11-display"),
        ("Wayland", "wayland"),
    ]
    .into_iter()
    .find_map(|(needle, tag)| text.contains(needle).then_some(tag))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(all(target_os = "linux", not(feature = "posix-cef-release")))]
    fn reaper_hints_need_an_exact_marker_and_an_independent_failure() {
        for key in ["sigkill", "signal", "one", "nonzero", "mismatch"] {
            let marker = format!("tao-reap:{key}");
            let hint = notice(marker.as_bytes()).unwrap();
            assert_eq!(hint, format!("reap-{key}"));
            assert_eq!(notice(format!("{marker} pid=456").as_bytes()), None);
            assert_eq!(notice(format!("prefix {marker}").as_bytes()), None);
            for (code, failure) in [
                (None, true),
                (Some(0), true),
                (Some(105), false),
                (Some(105), true),
            ] {
                let mut notices = BTreeSet::from([hint, "cef-fatal"]);
                retain_reap_hint(&mut notices, code, failure);
                assert_eq!(notices.contains(hint), code == Some(105) && failure);
                assert!(notices.contains("cef-fatal"));
            }
        }
        let mut ambiguous = BTreeSet::from(["reap-nonzero", "reap-signal"]);
        retain_reap_hint(&mut ambiguous, Some(105), true);
        assert!(ambiguous.is_empty());
    }

    #[test]
    #[cfg(feature = "posix-cef-release")]
    fn production_ignores_qa_reaper_markers() {
        assert_eq!(notice(b"tao-reap:one"), None);
        assert_eq!(notice(b"tao-reap:signal"), None);
    }

    #[test]
    fn engine_errors_cannot_become_a_path_or_message_log() {
        assert_eq!(notice(b"FATAL:page path and content"), Some("cef-fatal"));
        assert_eq!(notice(b"hidden page content"), None);
        assert_eq!(
            category(&io::Error::other("browser-network-handoff")),
            "browser-network-handoff"
        );
        for raw in [
            "browser-secret/token",
            "browser-my_device",
            "browser-123",
            "/tmp/private",
        ] {
            assert_eq!(category(&io::Error::other(raw)), "observer-error");
        }
    }
}
