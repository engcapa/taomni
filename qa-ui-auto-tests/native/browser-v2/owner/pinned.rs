//! Compare the materialized files to build-time pins again from the desktop.
//! The signed installer and harness have already verified the activation.
use super::ensure;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

type Table = &'static [(&'static str, u64, &'static str)];
const IMAGES: Table = include!(env!("OWNER_INVENTORY"));
const CONTROL: Table = include!(env!("OWNER_HARNESS"));

fn entries(root: &Path, path: &Path, output: &mut BTreeSet<String>) -> io::Result<()> {
    for child in fs::read_dir(path)? {
        let child = child?;
        let file = child.path();
        let name = file
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.to_str())
            .unwrap_or("");
        if child.file_type()?.is_dir() {
            ensure(name == "locales")?;
            entries(root, &file, output)?;
        } else {
            ensure(
                child.file_type()?.is_file()
                    && !name.is_empty()
                    && output.len() < 256
                    && output.insert(name.to_owned()),
            )?;
        }
    }
    Ok(())
}

fn verify(root: &Path, table: Table, images: bool) -> io::Result<()> {
    ensure(root.canonicalize()? == root)?;
    let mut actual = BTreeSet::new();
    entries(root, root, &mut actual)?;
    ensure(actual.len() == table.len())?;
    let mut buffer = vec![0; 512 * 1024];
    for &(name, expected, hash) in table {
        ensure(actual.remove(name))?;
        let path = root.join(name);
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let meta = file.metadata()?;
        ensure(
            meta.is_file()
                && meta.nlink() == 1
                && meta.len() == expected
                && meta.uid() == unsafe { libc::getuid() },
        )?;
        if images {
            let exec = matches!(name, "taomni_cef_host_qa" | "taomni_cef_qa");
            ensure(meta.mode() & 0o7777 == if exec { 0o500 } else { 0o400 })?;
        }
        let mut checksum = Sha256::new();
        let mut count = 0;
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure(count <= expected)?;
            checksum.update(&buffer[..n]);
        }
        let now = fs::symlink_metadata(&path)?;
        ensure(
            now.dev() == meta.dev()
                && now.ino() == meta.ino()
                && count == expected
                && checksum
                    .finalize()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
                    == hash,
        )?;
    }
    ensure(actual.is_empty())
}

#[cfg(not(qa_sdk_switch))]
pub fn check() -> io::Result<()> {
    check_table(IMAGES)
}

#[cfg(qa_sdk_switch)]
pub fn check_version(version: &str) -> io::Result<()> {
    use super::transition;
    const REPLACEMENT: Table = include!(env!("OWNER_UPDATE_INVENTORY"));
    match version {
        transition::ORIGINAL => check_table(IMAGES),
        transition::UPDATE => check_table(REPLACEMENT),
        _ => Err(io::Error::other("unrecognized SDK inventory")),
    }
}

fn check_table(images: Table) -> io::Result<()> {
    ensure(images.len() == 234)?;
    verify(Path::new("/opt/input/images"), images, true)?;
    verify(Path::new("/opt/input/harness"), CONTROL, false)
}
