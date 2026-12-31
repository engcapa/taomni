//! Reopen the actual installation inside the isolated Taomni desktop.
//! This file is not part of Core or the standalone SDK host. An ephemeral
//! public key and the exact archive identity are compiled into this one
//! QA executable. Never fetch a key from the mount, the UI or the host.
use super::ensure;
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use taomni_lib::plugin::{
    CORE_API_VERSION, ModuleManifest, PluginKind, PluginStatus, SnapshotMode,
    install::ModuleInstaller,
    verify::{TrustedComment, host_platform, verify_trusted_comment},
};

const RECEIPT: &[u8] = include_bytes!(env!("OWNER_SIGNED_MODULE"));
const MOUNT: &str = "/opt/qa-activation";
const SLUG: &str = "tao-browser";

fn rejected() -> io::Error {
    io::Error::other("invalid signed QA activation")
}

struct Input {
    path: PathBuf,
    file: File,
    previous: Metadata,
}

impl Input {
    fn open(path: PathBuf, max: u64) -> io::Result<Self> {
        ensure(path.canonicalize()? == path)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let previous = file.metadata()?;
        let mut mount = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: file owns the live descriptor. On success fstatvfs
        // initializes the supplied struct. No path supplied by the module.
        ensure(unsafe {
            libc::fstatvfs(file.as_raw_fd(), mount.as_mut_ptr()) == 0
                && mount.assume_init().f_flag & libc::ST_RDONLY != 0
                && previous.uid() == libc::getuid()
        })?;
        ensure(
            previous.is_file()
                && previous.nlink() == 1
                && previous.mode() & 0o7022 == 0
                && (1..=max).contains(&previous.len()),
        )?;
        Ok(Self {
            path,
            file,
            previous,
        })
    }

    fn consistent(&self) -> io::Result<()> {
        let a = &self.previous;
        for b in [self.file.metadata()?, fs::symlink_metadata(&self.path)?] {
            ensure(
                a.dev() == b.dev()
                    && a.ino() == b.ino()
                    && a.len() == b.len()
                    && a.ctime() == b.ctime()
                    && a.ctime_nsec() == b.ctime_nsec()
                    && b.nlink() == 1,
            )?;
        }
        Ok(())
    }

    fn contents(&mut self, sha: &str) -> io::Result<Vec<u8>> {
        let size = self.previous.len();
        ensure(size <= 1024 * 1024)?;
        let mut data = Vec::new();
        self.file.by_ref().take(size + 1).read_to_end(&mut data)?;
        ensure(data.len() as u64 == size && taomni_lib::plugin::verify::sha256_hex(&data) == sha)?;
        self.consistent()?;
        Ok(data)
    }
}

struct Pins(serde_json::Value);

impl Pins {
    fn get(&self, name: &str) -> io::Result<&str> {
        self.0[name].as_str().ok_or_else(rejected)
    }
}

fn verify_archive(dir: &Path, pins: &Pins, manifest: &ModuleManifest) -> io::Result<()> {
    let proof = dir.join(".taomni-trust");
    let key = STANDARD
        .decode(pins.get("public")?)
        .map_err(|_| rejected())?;
    let key = PublicKey::decode(std::str::from_utf8(&key).map_err(|_| rejected())?)
        .map_err(|_| rejected())?;
    let mut sig = Input::open(proof.join("signature.minisig"), 16 * 1024)?;
    let contents = sig.contents(pins.get("envelope")?)?;
    let signature = Signature::decode(std::str::from_utf8(&contents).map_err(|_| rejected())?)
        .map_err(|_| rejected())?;
    let size = pins.0["bytes"].as_u64().ok_or_else(rejected)?;
    ensure((1..=2 * 1024 * 1024 * 1024u64).contains(&size))?;
    let mut archive = Input::open(proof.join("package.taomni-plugin"), size)?;
    ensure(archive.previous.len() == size)?;
    // ED streaming only. A legacy signature cannot authorize this package.
    let mut stream = key.verify_stream(&signature).map_err(|_| rejected())?;
    let mut checksum = Sha256::new();
    let mut buffer = vec![0; 512 * 1024];
    let mut total = 0;
    loop {
        let n = archive.file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure(total <= size)?;
        checksum.update(&buffer[..n]);
        stream.update(&buffer[..n]);
    }
    ensure(
        total == size
            && checksum
                .finalize()
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>()
                == pins.get("archive")?,
    )?;
    stream.finalize().map_err(|_| rejected())?;
    verify_trusted_comment(
        signature.trusted_comment(),
        &TrustedComment {
            id: &manifest.id,
            version: &manifest.version,
            platform: host_platform(),
            core_api_version: CORE_API_VERSION,
            sha256: pins.get("archive")?,
        },
    )
    .map_err(|_| rejected())?;
    sig.consistent()?;
    archive.consistent()
}

fn validate(m: &ModuleManifest, version: &str) -> io::Result<()> {
    ensure(
        m.id == "taomni-plugin-tao-browser"
            && m.slug == SLUG
            && m.version == version
            && m.core_api_version == CORE_API_VERSION
            && m.min_core_version.is_none()
            && m.status == PluginStatus::Provisional
            && m.kind == PluginKind::RemoteClient
            && !m.removal_candidate
            && m.document.is_none()
            && host_platform() == "linux-x86_64"
            && m.platforms.len() == 1
            && m.platforms.contains(host_platform())
            && m.tabs.is_empty()
            && m.entry.protocol == 1
            && m.entry.frontend.is_none()
            && m.entry.host.as_deref() == Some("runtime/taomni_cef_host_qa")
            && m.commands.len() == 2
            && m.commands.contains("cefqa/open")
            && m.commands.contains("cefqa/close")
            && m.permissions.is_empty()
            && m.data_dir == "plugins/tao-browser"
            && m.data_schema_version == 1
            && m.backup_paths.is_empty()
            && m.legacy_tables.is_empty()
            && m.vault_fixed_keys.is_empty()
            && m.snapshot == SnapshotMode::File,
    )
}

// The clean version and signed runtime pair are pinned before installation.
// For a cold switch, only the private, external QA installer observer can
// provide the stage and the independently recorded rollback deadline.
struct History {
    previous: Option<&'static str>,
    until: Option<u64>,
}

impl History {
    fn initial(pins: &Pins, version: &str) -> io::Result<Self> {
        ensure(pins.get("version")? == version)?;
        ensure(pins.0.get("previous").is_none() && pins.0.get("until").is_none())?;
        Ok(Self {
            previous: None,
            until: None,
        })
    }

    fn agrees(&self, previous: Option<&str>, until: Option<u64>) -> bool {
        if previous != self.previous || until != self.until {
            return false;
        }
        match until {
            None => previous.is_none(),
            Some(deadline) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .is_ok_and(|now| (1..=604800).contains(&deadline.saturating_sub(now.as_secs()))),
        }
    }

    fn expected(&self, version: &str) -> serde_json::Value {
        let mut data =
            serde_json::json!({"activeVersion": version, "previousVersion": self.previous});
        if let Some(until) = self.until {
            data["rollbackUntil"] = serde_json::json!(until);
        }
        data
    }
}

pub struct Active {
    history: History,
    pointer: Input,
    installer: ModuleInstaller,
    pub manifest: ModuleManifest,
}

impl Active {
    #[cfg(not(qa_sdk_switch))]
    pub fn read(version: &str) -> io::Result<Self> {
        let pins = Pins(serde_json::from_slice(RECEIPT)?);
        let history = History::initial(&pins, version)?;
        Self::open(version, history, &pins, pins.get("pointer")?)
    }

    #[cfg(qa_sdk_switch)]
    pub fn from_stage(frame: &[u8]) -> io::Result<Self> {
        use super::transition;
        const UPDATE: &[u8] = include_bytes!(env!("OWNER_SIGNED_UPDATE"));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| rejected())?;
        let stage = transition::parse(frame, now.as_secs())?;
        let original = Pins(serde_json::from_slice(RECEIPT)?);
        let update = Pins(serde_json::from_slice(UPDATE)?);
        History::initial(&original, transition::ORIGINAL)?;
        History::initial(&update, transition::UPDATE)?;
        ensure(
            original.get("public")? == update.get("public")?
                && original.get("envelope")? != update.get("envelope")?
                && original.get("archive")? != update.get("archive")?,
        )?;
        let pins = if stage.version == transition::UPDATE {
            &update
        } else {
            &original
        };
        let history = History {
            previous: stage.previous,
            until: stage.until,
        };
        // Compute the expected bytes without opening active.json. Only a
        // bounded timestamp varies between runs. Do not copy the deadline
        // or select the runtime from a plugin, mounted pointer or the UI.
        let bytes = serde_json::to_vec_pretty(&history.expected(stage.version))?;
        let pointer: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if stage.previous.is_none() {
            ensure(pointer == pins.get("pointer")?)?;
        }
        Self::open(stage.version, history, pins, &pointer)
    }

    fn open(version: &str, history: History, pins: &Pins, expected: &str) -> io::Result<Self> {
        let installer = ModuleInstaller::new(MOUNT);
        let mut pointer = Input::open(installer.root().join(SLUG).join("active.json"), 4096)?;
        let json: serde_json::Value = serde_json::from_slice(&pointer.contents(expected)?)?;
        ensure(json == history.expected(version))?;
        let selected = installer.active_pointer(SLUG).map_err(|_| rejected())?;
        ensure(
            selected.active_version.as_deref() == Some(version)
                && history.agrees(
                    selected.previous_version.as_deref(),
                    selected.rollback_until,
                ),
        )?;
        let directory = installer
            .version_dir(SLUG, version)
            .map_err(|_| rejected())?;
        let mut module = Input::open(directory.join("module.json"), 64 * 1024)?;
        let manifest = serde_json::from_slice(&module.contents(pins.get("manifest")?)?)?;
        validate(&manifest, version)?;
        let mut inventory = Input::open(directory.join("qa-inventory.json"), 1024 * 1024)?;
        inventory.contents(pins.get("inventory")?)?;
        verify_archive(&directory, pins, &manifest)?;
        module.consistent()?;
        inventory.consistent()?;
        let active = Self {
            history,
            pointer,
            installer,
            manifest,
        };
        active.current()?;
        Ok(active)
    }

    pub fn current(&self) -> io::Result<()> {
        self.pointer.consistent()?;
        let current = self
            .installer
            .active_pointer(SLUG)
            .map_err(|_| rejected())?;
        ensure(
            current.active_version.as_ref() == Some(&self.manifest.version)
                && self
                    .history
                    .agrees(current.previous_version.as_deref(), current.rollback_until),
        )?;
        self.pointer.consistent()
    }
}
