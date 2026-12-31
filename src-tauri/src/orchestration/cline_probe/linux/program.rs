//! A deployment pin is an independent opt-in. Never discover executables
//! through a PTY catalog, npm shim, PATH search, requested path or account.
use super::{Owner, Result, denied};
use crate::orchestration::model_gateway::{fingerprint_matching, same_program};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{Metadata, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};

pub(super) const ENV: &str = "TAOMNI_ORCH_CLINE_ACP";
pub(super) const RELEASE: &str = "3.0.65";
const PACKAGE: &str = "@cline/cli-linux-x64";
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    package: String,
    version: String,
    pub executable: String,
    pub sha256: String,
    pub agent_name: String,
}

impl Pin {
    pub(super) fn parse(raw: &str) -> Result<Self> {
        if raw.is_empty() || raw.len() > 4096 {
            return Err(denied());
        }
        let pin: Self = serde_json::from_str(raw).map_err(|_| denied())?;
        let path = Path::new(&pin.executable);
        if pin.package != PACKAGE
            || pin.version != RELEASE
            || !matches!(
                pin.agent_name.as_str(),
                "cline" | "Cline" | "cline-cli" | "Cline CLI"
            )
            || pin.sha256.len() != 64
            || !pin
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || pin.sha256.bytes().all(|b| b == b'0')
            || !path.is_absolute()
            || path.file_name().and_then(|n| n.to_str()) != Some("cline")
            || pin.executable.len() > 1024
            || pin.executable.chars().any(char::is_control)
            || pin
                .executable
                .split('/')
                .skip(1)
                .any(|part| matches!(part, "" | ".." | "."))
            || ["/dev", "/proc", "/sys"]
                .iter()
                .any(|root| path.starts_with(*root))
        {
            return Err(denied());
        }
        Ok(pin)
    }

    pub(super) fn path(&self) -> &Path {
        Path::new(&self.executable)
    }
}

pub(super) enum Preparation {
    Missing,
    Mismatch,
    Ready(Program),
}

pub(super) struct Program {
    pub pin: Pin,
    pub reference: String,
    metadata: Metadata,
}

fn private_name(path: &Path, profile: &Path) -> bool {
    // Reject relabelled copies of a profile payload, link aliases, or
    // ancestors replaceable by another account. A sticky system temp root
    // is acceptable above a private directory, never as the direct parent.
    if !path.is_absolute()
        || path.starts_with(profile)
        || !path
            .canonicalize()
            .is_ok_and(|p| p.as_os_str() == path.as_os_str())
    {
        return false;
    }
    path.ancestors().skip(1).enumerate().all(|(depth, dir)| {
        dir.symlink_metadata().is_ok_and(|m| {
            m.is_dir()
                && (m.uid() == 0 || m.uid() == unsafe { libc::geteuid() })
                && (m.mode() & 0o022 == 0 || (depth > 0 && m.uid() == 0 && m.mode() & 0o1000 != 0))
        })
    })
}

fn native_header(header: &[u8; 64], size: u64) -> bool {
    let u16_at = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let offset = u64::from_le_bytes(header[32..40].try_into().unwrap());
    let count = u16_at(56);
    header[..7] == *b"\x7fELF\x02\x01\x01"
        && matches!(u16_at(16), 2 | 3)
        && u16_at(18) == 62
        && header[20..24] == 1u32.to_le_bytes()
        && u16_at(52) == 64
        && u16_at(54) == 56
        && (1..=128).contains(&count)
        && offset >= 64
        && offset
            .checked_add(56 * u64::from(count))
            .is_some_and(|end| end <= size)
}

impl Program {
    pub(super) fn inspect(pin: Pin, profile: &Path, live: &dyn Fn() -> bool) -> Result<Self> {
        let path = pin.path();
        let profile = profile.canonicalize().map_err(|_| denied())?;
        if !live() || !private_name(path, &profile) {
            return Err(denied());
        }
        let (digest, metadata) = fingerprint_matching(
            path,
            || if live() { Ok(()) } else { Err(denied()) },
            |m| m.nlink() == 1 && (120..=LIMIT).contains(&m.len()) && m.mode() & 0o100 != 0,
        )?;
        if digest != pin.sha256 || !live() {
            return Err(denied());
        }
        let mut reader = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| denied())?;
        let opened = reader.metadata().map_err(|_| denied())?;
        if opened.dev() != metadata.dev() || opened.ino() != metadata.ino() {
            return Err(denied());
        }
        let mut header = [0; 64];
        reader.read_exact(&mut header).map_err(|_| denied())?;
        if !native_header(&header, metadata.len())
            || !live()
            || !private_name(path, &profile)
            || same_program(path, &metadata).is_err()
        {
            return Err(denied());
        }
        let reference = hex::encode(Sha256::digest(
            json!([
                "taomni.cline.review.v1",
                pin,
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ])
            .to_string(),
        ));
        Ok(Self {
            pin,
            reference,
            metadata,
        })
    }

    pub(super) fn current(&self, owner: &Owner<'_>) -> bool {
        let path = self.pin.path();
        std::env::var(ENV)
            .ok()
            .and_then(|raw| Pin::parse(&raw).ok())
            .is_some_and(|pin| pin == self.pin)
            && owner
                .service
                .data_dir()
                .and_then(|profile| profile.canonicalize().ok())
                .is_some_and(|profile| private_name(path, &profile))
            && same_program(path, &self.metadata).is_ok()
    }

    pub(super) fn summary(&self, id: &str, ttl: Duration) -> Value {
        json!({
            "reviewId":id,"programRef":self.reference,
            "package":PACKAGE,"version":RELEASE,"agentName":self.pin.agent_name,
            "sha256":self.pin.sha256,"bytes":self.metadata.len(),
            "validForMs":ttl.as_millis() as u64
        })
    }
}

pub(super) fn prepare(owner: &Owner<'_>, live: &dyn Fn() -> bool) -> Preparation {
    let raw = match std::env::var(ENV) {
        Ok(raw) => raw,
        Err(std::env::VarError::NotPresent) => return Preparation::Missing,
        Err(_) => return Preparation::Mismatch,
    };
    let inspect = || {
        let profile = owner.service.data_dir().ok_or_else(denied)?;
        Program::inspect(Pin::parse(&raw)?, profile, live)
    };
    match inspect() {
        Ok(program) if program.current(owner) && live() => Preparation::Ready(program),
        _ => Preparation::Mismatch,
    }
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
