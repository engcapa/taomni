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

pub struct Active {
    pointer: Input,
    installer: ModuleInstaller,
    pub manifest: ModuleManifest,
}

impl Active {
    pub fn read(version: &str) -> io::Result<Self> {
        let pins = Pins(serde_json::from_slice(RECEIPT)?);
        ensure(pins.get("version")? == version)?;
        let installer = ModuleInstaller::new(MOUNT);
        let mut pointer = Input::open(installer.root().join(SLUG).join("active.json"), 4096)?;
        let json: serde_json::Value =
            serde_json::from_slice(&pointer.contents(pins.get("pointer")?)?)?;
        ensure(json == serde_json::json!({"activeVersion": version, "previousVersion": null}))?;
        let selected = installer.active_pointer(SLUG).map_err(|_| rejected())?;
        ensure(
            selected.active_version.as_deref() == Some(version)
                && selected.previous_version.is_none()
                && selected.rollback_until.is_none(),
        )?;
        let directory = installer
            .version_dir(SLUG, version)
            .map_err(|_| rejected())?;
        let mut module = Input::open(directory.join("module.json"), 64 * 1024)?;
        let manifest = serde_json::from_slice(&module.contents(pins.get("manifest")?)?)?;
        validate(&manifest, version)?;
        let mut inventory = Input::open(directory.join("qa-inventory.json"), 1024 * 1024)?;
        inventory.contents(pins.get("inventory")?)?;
        verify_archive(&directory, &pins, &manifest)?;
        module.consistent()?;
        inventory.consistent()?;
        let active = Self {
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
                && current.previous_version.is_none()
                && current.rollback_until.is_none(),
        )?;
        self.pointer.consistent()
    }
}
