//! The module signature authenticates the host, the archive and its index.
//! This second check binds the executable copy to that exact host build.
//! No configuration file, command-line argument or page can select a key.
use super::{failed, observation, security};
use crate::{
    pages::contexts::same,
    store::{redirected, unique},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
mod recovery;
#[cfg(all(test, feature = "windows-cef-local-qualification"))]
pub(super) use recovery::recover;
pub(super) use recovery::recover_or_pin;

const EXECUTABLE: &str = "taomni_browser.exe";
const NAMES: &str = "7ca2d707e2876a033c4fbfb3f468790e79873529a23e7cda208ff0a1a337ddb6";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    cef: String,
    files: BTreeMap<String, Entry>,
    #[serde(default)]
    pub(super) site: u16,
    #[serde(default)]
    pub(super) proxy: u16,
    #[serde(default)]
    pub(super) tls: u16,
    #[serde(default)]
    pub(super) reject: u16,
}

fn directory(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || redirected(&meta) || path.canonicalize()?.as_os_str() != path.as_os_str() {
        return Err(failed());
    }
    Ok(())
}
fn open(path: &Path) -> io::Result<File> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() || redirected(&info) || path.canonicalize()?.as_os_str() != path.as_os_str()
    {
        return Err(failed());
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    if !unique(&file) {
        return Err(failed());
    }
    Ok(file)
}
fn digest(file: &mut File) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut block = vec![0; 128 * 1024];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    file.rewind()?;
    Ok(format!("{:x}", hash.finalize()))
}
fn names(base: &Path) -> io::Result<BTreeSet<String>> {
    directory(base)?;
    let mut result = BTreeSet::new();
    for item in fs::read_dir(base)? {
        let item = item?;
        let name = item.file_name().into_string().map_err(|_| failed())?;
        if name == "locales" {
            directory(&item.path())?;
            for locale in fs::read_dir(item.path())? {
                let file = locale?;
                let key = file.file_name().into_string().map_err(|_| failed())?;
                if !file.file_type()?.is_file() || !result.insert(format!("locales/{key}")) {
                    return Err(failed());
                }
            }
        } else if !item.file_type()?.is_file() || !result.insert(name) {
            return Err(failed());
        }
    }
    Ok(result)
}

fn ports_allowed(ports: [u16; 4]) -> bool {
    if cfg!(any(
        feature = "windows-cef-release",
        feature = "windows-cef-comparison"
    )) {
        ports == [0; 4]
    } else {
        BTreeSet::from(ports).len() == 4 && ports.iter().all(|p| *p >= 1024)
    }
}

#[test]
fn fixture_endpoints_cannot_change_the_compiled_host_mode() {
    let release = cfg!(any(
        feature = "windows-cef-release",
        feature = "windows-cef-comparison"
    ));
    assert_eq!(ports_allowed([0; 4]), release);
    assert_eq!(ports_allowed([39181, 39182, 39183, 39184]), !release);
    assert!(!ports_allowed([39181, 39181, 39183, 39184]));
    assert!(!ports_allowed([0, 39182, 39183, 39184]));
}

impl Inventory {
    pub(super) fn load(install: &Path, pin: &str) -> io::Result<Self> {
        directory(install)?;
        let mut raw = Vec::new();
        open(&install.join("cef-index.json"))?
            .take(65537)
            .read_to_end(&mut raw)?;
        if raw.len() > 65536 || format!("{:x}", Sha256::digest(&raw)) != pin {
            return Err(failed());
        }
        let index: Self = serde_json::from_slice(&raw).map_err(io::Error::other)?;
        let keys = index.files.keys().cloned().collect::<Vec<_>>().join("\n");
        let ports = [index.site, index.proxy, index.tls, index.reject];
        if index.cef != "158.0.7"
            || !ports_allowed(ports)
            || index.files.len() != 236
            || format!("{:x}", Sha256::digest(keys.as_bytes())) != NAMES
            || index.files[EXECUTABLE].sha256
                != if cfg!(target_arch = "aarch64") {
                    "a544d40f34e8c413ed4a97b501d877239ebd1e80534020837df30422610ddd65"
                } else {
                    "9276dd95368eec72db195b27ab28c712b89defd6801c0845ddbb6445e71ed00b"
                }
            || index.files["libcef.dll"].sha256
                != if cfg!(target_arch = "aarch64") {
                    "7e264aefe04d0a63fafe8be3039a22dc934f122b2f7bbd19e749a532c3c3d696"
                } else {
                    "75d159c9ed66a0425742e417a9dbda917dc521f9a4275c51c6a9b1690cd23184"
                }
            || index
                .files
                .values()
                .any(|v| v.bytes == 0 || v.bytes > 512 * 1024 * 1024 || v.sha256.len() != 64)
        {
            return Err(failed());
        }
        Ok(index)
    }
    fn verify(&self, base: &Path) -> io::Result<BTreeMap<String, File>> {
        if names(base)?.iter().ne(self.files.keys()) {
            return Err(failed());
        }
        let mut locked = BTreeMap::new();
        for (name, entry) in &self.files {
            let mut file = open(&base.join(name))?;
            if file.metadata()?.len() != entry.bytes || digest(&mut file)? != entry.sha256 {
                return Err(failed());
            }
            locked.insert(name.clone(), file);
        }
        Ok(locked)
    }
}

// The locked files live until verification of the last process exit.
// The temporary owner contains only the verified code and empty startup
// directories, plus the disposable launch environment. No profile copy.
pub(in crate::pages::windows) struct Runtime {
    // The Job keeps this owner alive even if admission fails between
    // CreateProcess and returning the observer to the caller.
    pub(super) boundary: std::sync::OnceLock<std::sync::Mutex<super::filter::Boundary>>,
    locked: BTreeMap<String, File>,
    pub(super) directory: PathBuf,
    pub(super) startup: PathBuf,
    work: PathBuf,
    pub(super) sid: security::PackageSid,
    temp: tempfile::TempDir,
}

impl Runtime {
    // The Job or signed client did not prove an orderly close. Keep the
    // complete evidence required by recover(), including the AppContainer.
    // File and WFP handles still drop normally after the Job closes.
    pub(in crate::pages::windows) fn leave_for_recovery(&mut self) {
        self.temp.disable_cleanup(true);
        self.sid.leave_for_recovery();
    }

    pub(super) fn executable(&self) -> io::Result<&File> {
        self.locked.get(EXECUTABLE).ok_or_else(failed)
    }
    pub(super) fn create(
        index: &Inventory,
        install: &Path,
        data: &Path,
        generation: Uuid,
        owner: Uuid,
    ) -> io::Result<Self> {
        super::observation::stage("inventory");
        let mut originals = index.verify(&install.join("runtime"))?;
        super::observation::stage("copy");
        let name = recovery::name(owner)?;
        let temp = tempfile::Builder::new()
            .prefix(&name)
            .rand_bytes(0)
            .tempdir()?;
        let base = temp.path().canonicalize()?;
        directory(&base)?;
        let directory = base.join(format!("g-{}", &index.files[EXECUTABLE].sha256[..12]));
        let startup = base.join("network-startup");
        let work = base.join("launch");
        for path in [&directory, &startup, &work] {
            fs::create_dir(path)?;
        }
        fs::create_dir(startup.join("Dictionaries"))?;
        fs::create_dir(directory.join("locales"))?;
        for (name, source) in &mut originals {
            let mut target = File::create_new(directory.join(name))?;
            if io::copy(source, &mut target)? != index.files[name].bytes {
                return Err(failed());
            }
            target.flush()?;
        }
        super::observation::stage("copy-integrity");
        let locked = index.verify(&directory)?;
        super::observation::stage("container");
        let sid = security::prepare(&directory, &startup, EXECUTABLE)?;
        let result = Self {
            boundary: Default::default(),
            locked,
            directory,
            startup,
            work,
            sid,
            temp,
        };
        super::observation::stage("ownership");
        result.recheck()?;
        recovery::record(&result, &data.canonicalize()?, generation, owner)?;
        Ok(result)
    }

    pub(in crate::pages::windows) fn work(&self) -> &Path {
        &self.work
    }
    pub(in crate::pages::windows) fn recheck(&self) -> io::Result<&File> {
        if names(&self.directory)?.iter().ne(self.locked.keys()) {
            return Err(failed());
        }
        for (name, held) in &self.locked {
            if !same(held, &open(&self.directory.join(name))?)? {
                return Err(failed());
            }
        }
        self.locked.get(EXECUTABLE).ok_or_else(failed)
    }
    pub(super) fn retire(self) -> io::Result<()> {
        observation::stage("exit-dictionaries");
        let dictionaries = self.startup.join("Dictionaries");
        directory(&self.startup)?;
        directory(&dictionaries)?;
        if fs::read_dir(&self.startup)?.count() != 1
            || fs::read_dir(&dictionaries)?.next().is_some()
        {
            return Err(failed());
        }
        observation::stage("exit-container");
        self.sid.retire()?;
        drop(self.locked);
        observation::stage("exit-files");
        self.temp.close()
    }
}
