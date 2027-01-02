//! The signed host is compiled with the hash of this platform's inventory.
//! Verify the bytes copied into each one-use execution tree, including CEF
//! data, locales and helper signatures. Never execute an archive path.
use super::{failed, system};
use crate::pages::contexts::{Context, ordinary};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::pages) struct Entry {
    pub bytes: u64,
    pub sha256: String,
    pub executable: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    schema: u32,
    cef: String,
    platform: String,
    files: BTreeMap<String, Entry>,
    #[serde(skip)]
    source: PathBuf,
}

fn file(path: &Path, limit: u64) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let info = f.metadata()?;
    if !info.is_file()
        || info.nlink() != 1
        || info.len() == 0
        || info.len() > limit
        || info.mode() & 0o7022 != 0
        || path.canonicalize()? != path
    {
        return Err(failed());
    }
    Ok(f)
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file(path, limit)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(failed());
    }
    Ok(data)
}

fn safe(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && name
            .split('/')
            .all(|p| !matches!(p, "" | "." | "..") && p.trim() == p)
}

fn directory(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)?;
    if !ordinary(path) {
        return Err(failed());
    }
    Ok(())
}

impl Inventory {
    pub fn load(install: &Path, pin: &str) -> io::Result<Self> {
        if !ordinary(install) || pin.len() != 64 {
            return Err(failed());
        }
        let raw = read(&install.join("cef-index.json"), 2 * 1024 * 1024)?;
        if format!("{:x}", Sha256::digest(&raw)) != pin {
            return Err(failed());
        }
        let mut value: Inventory = serde_json::from_slice(&raw)?;
        value.source = install.join("runtime");
        if value.schema != 3
            || value.platform != system::PLATFORM
            || value.cef != "158.0.7+g8900448+chromium-158.0.8127.108"
            || !ordinary(&value.source)
            || !system::layout(&value.files)
            || value.files.len() > 4096
            || value.files.iter().any(|(name, v)| {
                !safe(name)
                    || v.bytes == 0
                    || v.bytes > 3 * 1024 * 1024 * 1024
                    || v.sha256.len() != 64
                    || !v
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
        {
            return Err(failed());
        }
        Ok(value)
    }

    fn extract(&self, base: &Path, diagnostic: bool) -> io::Result<()> {
        let mut dirs = BTreeSet::new();
        let mut buf = vec![0; 1024 * 1024];
        for (name, entry) in &self.files {
            #[cfg(target_os = "macos")]
            let Some(target) = system::selected(name, diagnostic) else {
                continue;
            };
            #[cfg(target_os = "linux")]
            let target = name;
            let source = self.source.join(name);
            let mut input = file(&source, entry.bytes)?;
            if input.metadata()?.len() != entry.bytes {
                return Err(failed());
            }
            let target: &str = target.as_ref();
            let dest = base.join(target);
            let mut parent = base.to_owned();
            for part in Path::new(target).parent().ok_or_else(failed)?.iter() {
                parent.push(part);
                if dirs.insert(parent.clone()) {
                    directory(&parent)?;
                }
            }
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(if entry.executable { 0o500 } else { 0o400 })
                .open(&dest)?;
            let mut hash = Sha256::new();
            let mut left = entry.bytes;
            while left > 0 {
                let size = buf.len().min(left as usize);
                input.read_exact(&mut buf[..size])?;
                hash.update(&buf[..size]);
                out.write_all(&buf[..size])?;
                left -= size as u64;
            }
            if input.read(&mut [0])? != 0
                || format!("{:x}", hash.finalize()) != entry.sha256
                || out.metadata()?.nlink() != 1
                || dest.canonicalize()? != dest
            {
                return Err(failed());
            }
        }
        system::seal(&app_root(base, diagnostic))
    }
}

fn app_root(base: &Path, diagnostic: bool) -> PathBuf {
    if cfg!(target_os = "macos") && diagnostic {
        base.join(taomni_browser_routing::windows_release::MAC_DIAGNOSTIC)
    } else {
        base.to_owned()
    }
}

#[cfg(target_os = "linux")]
mod orphan;

const MARKER: &str = ".cef-owner";
const LOCK: &str = ".cef-execution";
const RUNTIME: &str = ".cef-runtime-";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Proof {
    schema: u32,
    nonce: Uuid,
    generation: Uuid,
    launch: Uuid,
    dev: u64,
    ino: u64,
}

pub(super) struct Runtime {
    pub base: PathBuf,
    pub lock: File,
    parent: PathBuf,
    proof: Proof,
}

impl Runtime {
    pub fn stage(
        index: &Inventory,
        context: &Context,
        generation: Uuid,
        diagnostic: bool,
    ) -> io::Result<Self> {
        let runtime = Self::reserve(context, generation)?;
        if let Err(err) = index.extract(&runtime.base, diagnostic) {
            if runtime.retire().is_err() {
                context.quarantine();
            }
            return Err(err);
        }
        Ok(runtime)
    }

    fn reserve(context: &Context, generation: Uuid) -> io::Result<Self> {
        let parent = context.root().parent().ok_or_else(failed)?.to_path_buf();
        if !ordinary(&parent) || generation.is_nil() || context.launch.is_nil() {
            return Err(failed());
        }
        let nonce = context.runtime_nonce()?;
        if read(&parent.join(MARKER), 36)? != nonce.to_string().as_bytes() {
            return Err(failed());
        }
        #[cfg(target_os = "linux")]
        context.prepare_private_exit(nonce)?;
        let base = parent.join(format!("{RUNTIME}{nonce}"));
        directory(&base)?;
        let meta = base.metadata()?;
        let proof = Proof {
            schema: 1,
            nonce,
            generation,
            launch: context.launch,
            dev: meta.dev(),
            ino: meta.ino(),
        };
        let mut lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(parent.join(LOCK))?;
        lock.try_lock().map_err(|_| failed())?;
        serde_json::to_writer(&mut lock, &proof)?;
        lock.sync_all()?;
        Ok(Self {
            parent,
            base,
            lock,
            proof,
        })
    }

    pub fn image(&self, diagnostic: bool) -> PathBuf {
        app_root(&self.base, diagnostic).join(system::IMAGE)
    }

    // Re-open the marker, descriptor and directory. Even knowing a stale
    // name does not allow deleting a replacement directory or following it.
    fn validate(&self) -> io::Result<()> {
        let path = self.parent.join(LOCK);
        let lock = file(&path, 1024)?;
        let expected = self.lock.metadata()?;
        let actual = lock.metadata()?;
        let dir = self.base.symlink_metadata()?;
        if expected.dev() != actual.dev()
            || expected.ino() != actual.ino()
            || self.proof != serde_json::from_reader::<_, Proof>(lock)?
            || self.proof.schema != 1
            || self.proof.nonce.get_version_num() != 4
            || self.proof.launch.get_version_num() != 4
            || self.proof.generation.is_nil()
            || self.proof.dev != dir.dev()
            || self.proof.ino != dir.ino()
            || !ordinary(&self.base)
            || self.base != self.parent.join(format!("{RUNTIME}{}", self.proof.nonce))
            || read(&self.parent.join(MARKER), 36)? != self.proof.nonce.to_string().as_bytes()
        {
            return Err(failed());
        }
        Ok(())
    }

    // With a failed protocol the owner stays quarantined in this host.
    // Keep the original descriptor proof and directory inode together so
    // only recover() can reclaim them after a fresh, independent census.
    pub fn after_reap(self, keep_proof: bool) -> io::Result<bool> {
        if keep_proof {
            self.validate()?;
            return Ok(false);
        }
        self.retire()?;
        Ok(true)
    }

    fn retire(self) -> io::Result<()> {
        self.validate()?;
        // Platform reaping precedes removal. remove_dir_all never follows
        // symlinks. Mac framework aliases are verified by the bundle owner.
        fs::remove_dir_all(&self.base)?;
        fs::remove_file(self.parent.join(LOCK))
    }
}

fn present(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn recover(parent: &Path) -> io::Result<()> {
    recover_with(parent, system::verify_retired)
}

fn recover_with(parent: &Path, census: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    if !ordinary(parent) {
        return Err(failed());
    }
    let marker = parent.join(MARKER);
    let record = parent.join(LOCK);
    if !present(&record)? {
        if !present(&marker)? {
            return Ok(());
        }
        // V2.1 predated execution proofs. Only Linux has a separately
        // verified census for its installed executable and surviving helpers.
        #[cfg(target_os = "linux")]
        return orphan::recover(parent);
        #[cfg(not(target_os = "linux"))]
        return Err(failed());
    }
    let owner = file(&marker, 36)?;
    owner.try_lock().map_err(|_| failed())?;
    let lock = file(&record, 1024)?;
    // The same open file description is also locked in the outer guard
    // until waitpid confirms the complete isolated process tree has exited.
    lock.try_lock().map_err(|_| failed())?;
    let proof: Proof = serde_json::from_slice(&read(&record, 1024)?)?;
    let base = parent.join(format!("{RUNTIME}{}", proof.nonce));
    let runtime = Runtime {
        base,
        parent: parent.to_owned(),
        lock,
        proof,
    };
    runtime.validate()?;
    census(&runtime.base)?;
    // Keep the locked owner bound to this path across the census. Copying
    // the same nonce into a replacement file does not transfer its lock.
    let expected = owner.metadata()?;
    let current = file(&marker, 36)?.metadata()?;
    if expected.dev() != current.dev() || expected.ino() != current.ino() {
        return Err(failed());
    }
    let generation = runtime.proof.generation;
    runtime.retire()?;
    fs::remove_file(marker)?;
    super::super::temporary::retire_interrupted(parent, generation)
}

#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn relative_inventory_and_control_files_do_not_follow_links() {
        for value in [
            "", "/x", "../x", "a/./b", "a//b", "a/..", "x\\z", "a:\n", "a /b",
        ] {
            assert!(!safe(value));
        }
        assert!(safe(
            "app/Contents/Frameworks/Chromium Embedded Framework.framework/Versions/A/Resources/en.pak"
        ));
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("proof");
        fs::write(&path, b"isolated").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read(&path, 8).unwrap(), b"isolated");
        assert!(read(&path, 7).is_err());
        std::os::unix::fs::symlink(&path, root.join("link")).unwrap();
        assert!(read(&root.join("link"), 8).is_err());
        fs::hard_link(&path, root.join("hard")).unwrap();
        assert!(read(&path, 8).is_err());
    }

    #[test]
    fn quarantined_profile_can_load_module_settings_but_no_page_or_diagnostic() {
        use super::super::{Installed, Platform};
        use std::sync::Arc;
        use taomni_browser_routing::portable::Network;
        let tmp = tempfile::tempdir().unwrap();
        let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
        let data = session.store.data_path().to_owned();
        fs::write(data.join(MARKER), b"foreign").unwrap();
        let host = Arc::new(Installed {
            quarantined: recover(&data).is_err(),
            restricted: true,
            comparison: false,
            generation: session.pages.generation,
            data: data.clone(),
            inventory: Arc::new(Inventory {
                schema: 3,
                cef: String::new(),
                platform: system::PLATFORM.into(),
                files: BTreeMap::new(),
                source: data.clone(),
            }),
            display: Err("test-display"),
        });
        assert!(host.profile_blocked());
        assert!(host.route(&Network::Direct).is_err());
        assert_eq!(
            host.diagnostic_blocked(&Network::Direct),
            Some("browser-profile-quarantined")
        );
        session.pages.bind(host).unwrap();
        let state = session.state();
        assert_eq!(state["engine"], "blocked");
        assert_eq!(state["reason"], "browser-profile-quarantined");
        assert!(state["settings"].is_object());
        assert!(!session.pages.ready());
        assert_eq!(session.pages.route(&Network::Direct).unwrap(), "blocked");
        assert_eq!(fs::read(data.join(MARKER)).unwrap(), b"foreign");
    }
}
