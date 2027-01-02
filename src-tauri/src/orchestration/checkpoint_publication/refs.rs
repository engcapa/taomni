//! Exact, direct tree refs only. The name and prior object of every
//! retirement are known before Git receives a transaction.
use super::*;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) type Inventory = BTreeMap<String, String>;
pub(super) const PREFIX: &str = "refs/taomni/checkpoints/";
pub(super) const ARTIFACTS: &str = "refs/taomni/artifacts/";
pub(super) const CANDIDATES: &str = "refs/taomni/candidates/";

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

fn directory_id(path: &Path) -> Result<String> {
    crate::orchestration::directory_identity::directory_id(path).map_err(|_| changed())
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
    transact(repo, &spec, check)
}

pub(super) fn retire_artifact(
    repo: &Repo,
    reference: &str,
    tree: &str,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let spec = retirement_line(reference, tree)?;
    transact(repo, &spec, check)
}

fn retirement_line(reference: &str, tree: &str) -> Result<String> {
    if !reference.starts_with(ARTIFACTS) || !valid_ref(reference) || !oid(tree) {
        return Err(invalid());
    }
    Ok(format!("start\ndelete {reference} {tree}\nprepare\n"))
}

/// A candidate is a new private commit ref, not a checkpoint or a tree.
/// Keep the general create/delete grammar closed to this namespace.
pub(super) struct CandidateUpdate {
    publish: String,
    absence: String,
    observation_prefix: String,
    width: usize,
}

impl CandidateUpdate {
    pub(super) fn new(
        reference: &str,
        object: &str,
        artifact: &str,
        tree: &str,
        branch: &str,
        parent: &str,
    ) -> Result<Self> {
        let suffix = artifact.strip_prefix(ARTIFACTS).ok_or_else(invalid)?;
        let local = branch.strip_prefix("refs/heads/").ok_or_else(invalid)?;
        if !valid_ref(artifact)
            || reference.strip_prefix(CANDIDATES) != Some(suffix)
            || local.len() > 255
            || local.split('/').count() > 32
            || !local.split('/').all(segment)
            || ![object, tree, parent]
                .iter()
                .all(|id| id.len() == object.len() && oid(id))
            || object == parent
            || object == tree
            || parent == tree
        {
            return Err(invalid());
        }
        let guards = format!("verify {artifact} {tree}\nverify {branch} {parent}\nprepare\n");
        Ok(Self {
            publish: format!("start\ncreate {reference} {object}\n{guards}"),
            observation_prefix: format!(
                "start\nverify {reference} {object}\nverify {artifact} {tree}\nverify {branch} "
            ),
            width: object.len(),
            // Empty old OID means the exact destination must not exist.
            // Git holds its ref lock, plus the two source locks, at prepare.
            absence: format!(
                "start\nverify {reference} {}\n{guards}",
                "0".repeat(object.len())
            ),
        })
    }

    pub(super) fn publish(
        self,
        repo: &Repo,
        check: impl FnOnce() -> Result<()>,
        authorize: &Authorizer<'_>,
    ) -> Result<()> {
        transact_with(repo, &self.publish, check, Some(authorize))
    }

    /// A verify-only ref transaction: no create, delete or update, even on
    /// success. The caller settles its *SQLite* reservation while Git holds
    /// these names, fencing any in-flight private publisher at the boundary.
    pub(super) fn verify_absence(
        self,
        repo: &Repo,
        check: impl FnOnce() -> Result<()>,
        settle: &Authorizer<'_>,
    ) -> Result<()> {
        transact_with(repo, &self.absence, check, Some(settle))
    }

    /// All three names must have the independently observed exact direct
    /// values together. Verification never creates, updates or deletes a ref.
    pub(super) fn verify_observation(
        self,
        repo: &Repo,
        tip: &str,
        check: impl FnOnce() -> Result<()>,
        finish: &Authorizer<'_>,
    ) -> Result<()> {
        if !oid(tip) || tip.len() != self.width {
            return Err(invalid());
        }
        let spec = format!("{}{tip}\nprepare\n", self.observation_prefix);
        transact_with(repo, &spec, check, Some(finish))
    }

    #[cfg(test)]
    pub(super) fn commands(&self) -> &str {
        &self.publish
    }
}

pub(super) fn candidate_command(repo: &Repo) -> Command {
    let mut git = WorktreeManager::git_command(&repo.root);
    git.env("GIT_DIR", &repo.common)
        .env("GIT_COMMON_DIR", &repo.common)
        .env("GIT_WORK_TREE", &repo.root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "--no-pager",
            "--no-replace-objects",
            "-c",
            "core.logAllRefUpdates=false",
        ]);
    git
}

pub(super) type Authorizer<'a> = dyn Fn(&mut dyn FnMut() -> Result<()>) -> Result<()> + 'a;

/// A skipped callback cannot count as a write. Once started, an error
/// cannot prove that Git did not receive the command.
pub(super) fn guarded_write(
    authorize: &Authorizer<'_>,
    action: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut pending = Some(action);
    let mut written = false;
    let result = authorize(&mut || {
        let write = pending.take().ok_or_else(unknown)?;
        write()?;
        written = true;
        Ok(())
    });
    if pending.is_some() {
        return result.and_then(|_| Err(changed()));
    }
    if !written || result.is_err() {
        return Err(unknown());
    }
    Ok(())
}

fn transact(repo: &Repo, spec: &str, check: impl FnOnce() -> Result<()>) -> Result<()> {
    transact_with(repo, spec, check, None)
}

fn transact_with(
    repo: &Repo,
    spec: &str,
    check: impl FnOnce() -> Result<()>,
    authorize: Option<&Authorizer<'_>>,
) -> Result<()> {
    repo.check()?;
    let mut cmd = if authorize.is_some() {
        candidate_command(repo)
    } else {
        WorktreeManager::git_command(&repo.root)
    };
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
        if let Some(gate) = authorize {
            let mut started = false;
            let result = repo.check().and_then(|_| check()).and_then(|_| {
                guarded_write(gate, || {
                    started = true;
                    input.write_all(b"commit\n").map_err(|_| unknown())
                })
            });
            if let Err(error) = result {
                // A known refusal after prepare must release Git's locks.
                // Do not send anything further if commit may have started.
                if !started && input.write_all(b"abort\n").is_ok() {
                    drop(input);
                    if ack("abort: ok").is_ok() {
                        let _ = wait_git(&mut child);
                    }
                }
                return Err(error);
            }
        } else {
            repo.check()?;
            check()?;
            input.write_all(b"commit\n").map_err(|_| unknown())?;
        }
        drop(input);
        ack("commit: ok").map_err(|_| unknown())?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = child.kill();
    }
    if authorize.is_some() && outcome.is_ok() {
        wait_git(&mut child).map_err(|_| unknown())?;
    } else {
        let status = child.wait().map_err(|_| unknown())?;
        outcome?;
        if !status.success() {
            return Err(unknown());
        }
    }
    repo.check().map_err(|_| unknown())
}

/// Close the post-acknowledgement wait as well as the object writer's wait.
/// Both commands have a bounded input and tiny machine-readable output.
pub(super) fn wait_git(child: &mut Child) -> Result<()> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(changed()),
            Ok(None) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(changed());
            }
        }
    }
}

pub(in crate::orchestration) fn publish_artifact(
    root: &Path,
    task: &str,
    dispatch: &str,
    tree: &str,
) -> Result<(String, super::artifacts::Publication)> {
    let key = format!("{ARTIFACTS}{task}/{dispatch}");
    let repo = Repo::open(root)?;
    publish(&repo, &key, tree, &[], || Ok(()))?;
    Ok((
        key.clone(),
        super::artifacts::Publication::new(repo, key, tree.to_owned()),
    ))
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
    fn r174_a_retirement_can_delete_only_one_fully_qualified_artifact_at_its_exact_oid() {
        let key = "refs/taomni/artifacts/T-1/d-2";
        let tree = "a".repeat(40);
        assert_eq!(
            retirement_line(key, &tree).unwrap(),
            format!("start\ndelete {key} {tree}\nprepare\n")
        );
        for wrong in [
            "refs/taomni/artifacts/T/d/child",
            "refs/heads/main",
            "refs/taomni/checkpoints/T/d",
            "refs/taomni/artifacts/../d",
            "refs/taomni/artifacts/a/d\ncommit",
        ] {
            assert!(retirement_line(wrong, &tree).is_err());
        }
        for bad in [
            "".to_owned(),
            "0".repeat(40),
            "a".repeat(41),
            "b".repeat(39) + "\n",
        ] {
            assert!(retirement_line(key, &bad).is_err());
        }
    }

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
