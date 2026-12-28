//! Exact, direct tree refs only. The name and prior object of every
//! retirement are known before Git receives a transaction.
use super::*;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;

pub(super) type Inventory = BTreeMap<String, String>;
pub(super) const PREFIX: &str = "refs/taomni/checkpoints/";
const ARTIFACTS: &str = "refs/taomni/artifacts/";

pub(super) fn segment(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.as_bytes()[0].is_ascii_alphanumeric()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !v.contains("..")
        && !v.ends_with('.')
        && !v.to_ascii_lowercase().ends_with(".lock")
}

pub(in crate::orchestration) fn name(thread: &str, turn: &str) -> Result<String> {
    if !segment(thread) || !segment(turn) || thread.to_ascii_lowercase().starts_with("artifacts-") {
        return Err(invalid());
    }
    Ok(format!("{PREFIX}{thread}/{turn}"))
}

fn valid_ref(value: &str) -> bool {
    value
        .strip_prefix(PREFIX)
        .or_else(|| value.strip_prefix(ARTIFACTS))
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(a, b)| segment(a) && segment(b))
}

pub(super) fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value.bytes().any(|b| b != b'0')
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(unix)]
fn directory_id(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.symlink_metadata().map_err(|_| changed())?;
    if !meta.is_dir() {
        return Err(changed());
    }
    Ok(format!("{}:{}", meta.dev(), meta.ino()))
}

#[cfg(windows)]
fn directory_id(path: &Path) -> Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0200_0000 | 0x0020_0000)
        .open(path)
        .map_err(|_| changed())?;
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: the owned directory handle remains open until the call has
    // initialized its output. Do not accept a reparse point as identity.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) } == 0 {
        return Err(changed());
    }
    let info = unsafe { info.assume_init() };
    if info.dwFileAttributes & 0x410 != 0x10 {
        return Err(changed());
    }
    Ok(format!(
        "{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}

#[cfg(not(any(windows, unix)))]
fn directory_id(_: &Path) -> Result<String> {
    Err(changed())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Repo {
    pub root: PathBuf,
    pub common: PathBuf,
    pub location: String,
    pub identity: String,
}

impl Repo {
    pub(super) fn open(root: &Path) -> Result<Self> {
        if !root.is_absolute() {
            return Err(invalid());
        }
        let root = root.canonicalize().map_err(|_| invalid())?;
        let git = |arg: &str| -> Result<PathBuf> {
            let raw =
                WorktreeManager::run_safe_git(&root, &["rev-parse", "--path-format=absolute", arg])
                    .map_err(|_| invalid())?;
            if raw.chars().any(char::is_control) {
                return Err(invalid());
            }
            Path::new(&raw).canonicalize().map_err(|_| invalid())
        };
        if root != git("--show-toplevel")? {
            return Err(invalid());
        }
        let common = git("--git-common-dir")?;
        if common.file_name() != Some(std::ffi::OsStr::new(".git")) {
            return Err(invalid());
        }
        let location = directory_id(&root)?;
        let identity = digest(&(&common, directory_id(&common)?))?;
        Ok(Self {
            root,
            common,
            location,
            identity,
        })
    }
    pub(super) fn check(&self) -> Result<()> {
        if Self::open(&self.root)? != *self {
            return Err(changed());
        }
        Ok(())
    }
    pub(super) fn inventory(&self) -> Result<Inventory> {
        let raw = WorktreeManager::run_safe_git_raw(
            &self.root,
            &[
                "for-each-ref",
                "--count=4097",
                "--sort=refname",
                "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
                PREFIX,
            ],
        )
        .map_err(|_| changed())?;
        parse_inventory(&raw)
    }
}

pub(super) fn parse_inventory(raw: &str) -> Result<Inventory> {
    let mut refs = Inventory::new();
    for line in raw.lines() {
        let parts = line.split('\t').collect::<Vec<_>>();
        let [key, value, "tree", ""] = parts.as_slice() else {
            return Err(changed());
        };
        if refs.len() >= 4096
            || !key.starts_with(PREFIX)
            || !valid_ref(key)
            || !oid(value)
            || refs.insert((*key).into(), (*value).into()).is_some()
        {
            return Err(changed());
        }
    }
    Ok(refs)
}

fn transaction_line(new: &str, tree: &str, retire: &[Prior]) -> Result<String> {
    if !oid(tree) || !valid_ref(new) || retire.len() > MAX_RETIRE {
        return Err(invalid());
    }
    let mut spec = format!("start\ncreate {new} {tree}\n");
    for old in retire {
        if name(&old.thread, &old.turn)? != old.reference
            || old.reference == new
            || !oid(&old.tree)
            || old.tree.len() != tree.len()
        {
            return Err(invalid());
        }
        spec.push_str(&format!("delete {} {}\n", old.reference, old.tree));
    }
    spec.push_str("prepare\n");
    Ok(spec)
}

/// After Git takes all ref locks, independently verify the old direct
/// targets before sending commit. EOF, rejection or timeout aborts the
/// transaction. The caller reconciles uncertain publication from disk.
pub(super) fn publish(
    repo: &Repo,
    new: &str,
    tree: &str,
    retire: &[Prior],
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let spec = transaction_line(new, tree, retire)?;
    repo.check()?;
    let mut cmd = WorktreeManager::git_command(&repo.root);
    let mut child = cmd
        .args(["update-ref", "--no-deref", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| changed())?;
    let outcome = (|| {
        let mut input = child.stdin.take().ok_or_else(changed)?;
        let output = child.stdout.take().ok_or_else(changed)?;
        let (tx, rx) = mpsc::sync_channel(3);
        std::thread::Builder::new()
            .name("checkpoint-ref-ack".into())
            .spawn(move || {
                for line in BufReader::new(output.take(256)).lines().take(3) {
                    let Ok(text) = line else { break };
                    if tx.send(text).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| changed())?;
        let ack = |v: &str| -> Result<()> {
            if rx.recv_timeout(Duration::from_secs(5)).as_deref() != Ok(v) {
                return Err(changed());
            }
            Ok(())
        };
        input.write_all(spec.as_bytes()).map_err(|_| changed())?;
        ack("start: ok")?;
        ack("prepare: ok")?;
        repo.check()?;
        check()?;
        input.write_all(b"commit\n").map_err(|_| unknown())?;
        drop(input);
        ack("commit: ok").map_err(|_| unknown())?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| unknown())?;
    outcome?;
    if !status.success() {
        return Err(unknown());
    }
    repo.check().map_err(|_| unknown())
}

pub(in crate::orchestration) fn publish_artifact(
    root: &Path,
    task: &str,
    dispatch: &str,
    tree: &str,
) -> Result<String> {
    let key = format!("{ARTIFACTS}{task}/{dispatch}");
    let repo = Repo::open(root)?;
    publish(&repo, &key, tree, &[], || Ok(()))?;
    Ok(key)
}

pub(in crate::orchestration) fn verify_tree(
    root: &Path,
    reference: &str,
    tree: &str,
) -> Result<()> {
    if !valid_ref(reference) || !oid(tree) {
        return Err(invalid());
    }
    let raw = WorktreeManager::run_safe_git_raw(
        root,
        &[
            "for-each-ref",
            "--count=2",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            reference,
        ],
    )
    .map_err(|_| changed())?;
    if raw.lines().collect::<Vec<_>>() != [format!("{reference}\t{tree}\ttree\t")] {
        return Err(changed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r150_transaction_cannot_replace_existing_refs_or_delete_without_the_reviewed_tree() {
        let new = name("thread", "new").unwrap();
        let old = name("thread", "old").unwrap();
        let tree = "a".repeat(40);
        let before = "b".repeat(40);
        let mut prior = Prior {
            reference: old.clone(),
            thread: "thread".into(),
            turn: "old".into(),
            tree: before.clone(),
            created: 1,
            root: "repo".into(),
            completeness: "complete".into(),
            skipped: "[]".into(),
        };
        let spec = transaction_line(&new, &tree, &[prior.clone()]).unwrap();
        assert_eq!(
            spec,
            format!("start\ncreate {new} {tree}\ndelete {old} {before}\nprepare\n")
        );
        assert!(transaction_line("refs/heads/main", &tree, &[]).is_err());
        assert!(transaction_line(&old, &tree, &[prior.clone()]).is_err());
        prior.tree = "0".repeat(40);
        assert!(transaction_line(&new, &tree, &[prior.clone()]).is_err());
        prior.tree = before;
        prior.reference = "refs/heads/other".into();
        assert!(transaction_line(&new, &tree, &[prior]).is_err());
    }
}
