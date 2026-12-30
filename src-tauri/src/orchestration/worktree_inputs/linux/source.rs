//! Use the pinned commit to determine eligible root-level names. Listing
//! names must never open the ignored files in the original checkout.
use super::*;
use crate::orchestration::{directory_identity::directory_id, picker_input};
use std::{fs::File, io::Read, os::unix::fs::MetadataExt};
use zeroize::Zeroizing;

pub(super) use super::super::public::{LIMIT, candidate, public};

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Catalog {
    pub config: String,
    pub repository: String,
    pub common: String,
    pub names: Vec<String>,
    pub generators: Vec<crate::orchestration::worktrees::WorktreeSetupCommand>,
}

impl Catalog {
    pub(super) fn from_config(
        config: WorktreeConfig,
        digest: String,
        repo: String,
        git: String,
    ) -> Result<Self> {
        let mut names = Vec::new();
        for name in config.copy_ignored {
            if !candidate(&name) {
                continue;
            }
            if names.iter().any(|n: &String| n.eq_ignore_ascii_case(&name)) {
                return Err(denied());
            }
            names.push(name);
        }
        let mut generators = Vec::new();
        for step in config.setup {
            if let Some(output) = &step.reviewed_output {
                if !candidate(&output.file) || super::setup::script(&step).is_none() {
                    return Err(denied());
                }
                generators.push(step);
            }
        }
        Ok(Self {
            generators,
            config: digest,
            repository: repo,
            common: git,
            names,
        })
    }

    pub(super) fn verify_dirs(&self, root: &Path) -> Result<()> {
        if self.repository != dir_id(root)? || self.common != dir_id(&root.join(".git"))? {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn read(plan: &Plan, profile: &Path) -> Result<Self> {
        let root = &plan.root;
        picker_input::validate_root(root, profile).map_err(|_| denied())?;
        let repo = dir_id(root)?;
        let git = dir_id(&root.join(".git"))?;
        let listing = WorktreeManager::run_safe_git_raw(
            root,
            &["ls-tree", "-z", "--full-tree", &plan.commit, "--", CONFIG],
        )
        .map_err(|_| changed())?;
        if listing.is_empty() {
            return Ok(Self {
                repository: repo,
                common: git,
                config: String::new(),
                names: vec![],
                generators: vec![],
            });
        }
        let oid = listing
            .strip_prefix("100644 blob ")
            .and_then(|v| v.strip_suffix("\t.taomni/worktree.json\0"))
            .filter(|v| is_id(v, 40))
            .ok_or_else(denied)?;
        let length = WorktreeManager::run_safe_git(root, &["cat-file", "-s", oid])
            .map_err(|_| changed())?
            .parse::<usize>()
            .map_err(|_| denied())?;
        if !(1..=65536).contains(&length) {
            return Err(denied());
        }
        let raw = WorktreeManager::run_safe_git_raw(root, &["cat-file", "blob", oid])
            .map_err(|_| changed())?;
        if raw.len() != length {
            return Err(changed());
        }
        let (cfg, digest) = parse_and_validate_worktree_config(&raw).map_err(|_| denied())?;
        let value = Self::from_config(cfg, digest, repo, git)?;
        value.verify_dirs(root)?;
        Ok(value)
    }
}

pub(super) fn dir_id(root: &Path) -> Result<String> {
    let opened = ScopedRoot::new_exact_unix(root).map_err(|_| denied())?;
    let id = directory_id(root).map_err(|_| denied())?;
    if !opened.is_current_exact_unix().unwrap_or(false) {
        return Err(changed());
    }
    Ok(id)
}

pub(super) fn ignored(root: &Path, name: &str, existing: bool) -> Result<()> {
    if !candidate(name) {
        return Err(denied());
    }
    let git =
        |args: &[&str]| WorktreeManager::run_safe_git_bytes(root, args).map_err(|_| changed());
    if !git(&["ls-files", "--cached", "-z", "--", name])?.is_empty()
        || git(&["check-ignore", "--no-index", "--", name])? != format!("{name}\n").as_bytes()
        || existing
            && git(&[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "-z",
                "--",
                name,
            ])? != format!("{name}\0").as_bytes()
    {
        return Err(changed());
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Stamp {
    pub file: String,
    pub evidence: String,
    pub sha256: String,
    pub bytes: usize,
}

fn identity(file: &File, dev: u64) -> Result<(u64, u64, u64, i64, i64, i64, i64, u32)> {
    let m = file.metadata().map_err(|_| denied())?;
    if !m.is_file()
        || m.nlink() != 1
        || m.ino() == 0
        || m.dev() != dev
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o7133 != 0
        || !(1..=LIMIT as u64).contains(&m.len())
    {
        return Err(denied());
    }
    Ok((
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
        m.mode(),
    ))
}

// No shell, plugins, remote session, model or original path is involved.
// Re-open by name after the bounded read to detect replacement or relink.
pub(super) fn read(root: &Path, name: &str, epoch: u64) -> Result<(Stamp, Zeroizing<String>)> {
    if !candidate(name) {
        return Err(denied());
    }
    let folder = dir_id(root)?;
    let dev = root.symlink_metadata().map_err(|_| denied())?.dev();
    let open = || {
        picker_input::input(root, &root.join(name))
            .map(|i| i.file)
            .map_err(|_| denied())
    };
    let file = open()?;
    let mark = identity(&file, dev)?;
    let mut body = Zeroizing::new(String::new());
    (&file)
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut body)
        .map_err(|_| denied())?;
    if body.len() != mark.2 as usize
        || !public(&body, epoch)
        || mark != identity(&file, dev)?
        || mark != identity(&open()?, dev)?
        || folder != dir_id(root)?
    {
        return Err(changed());
    }
    Ok((
        Stamp {
            file: name.to_owned(),
            evidence: hash(&(folder, mark))?,
            sha256: hex::encode(Sha256::digest(body.as_bytes())),
            bytes: body.len(),
        },
        body,
    ))
}
