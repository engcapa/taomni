//! A separate, local-only proof of Git's successful return. Never infer
//! original ownership from a directory that happens to be missing.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, directory_identity::directory_id,
    local_document::regular_file,
};
use std::{fs, io::Read};

const PREFIX: &str = "artifact.retire.v1.checkout.";

#[derive(PartialEq, Eq, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct Origin {
    pub(super) repo: Repo,
    pub(super) checkout: PathBuf,
    pub(super) branch: String,
    pub(super) head: String,
    pub(super) parent: String,
    pub(super) object: String,
    pub(super) admin: String,
    pub(super) admin_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Receipt {
    pub(super) origin: Origin,
    pub(super) binding: String,
    pub(super) verified_at_ms: Option<i64>,
}

fn identity(path: &Path) -> Result<String> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| changed())? != path {
        return Err(changed());
    }
    directory_id(path).map_err(|_| changed())
}

fn absent(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(changed()),
    }
}

fn valid(path: &Path) -> bool {
    path.to_str().is_some_and(|raw|raw.len()<=4096&&!raw.chars().any(|c|c.is_control() ||
        matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')))
}

fn reference(branch: &str) -> Result<String> {
    if !(branch.starts_with("taomni/") || branch.starts_with("race/"))
        || branch.len() > 256
        || !branch.split('/').all(refs::segment)
    {
        return Err(changed());
    }
    Ok(format!("refs/heads/{branch}"))
}

fn admin_parent(repo: &Repo) -> Result<PathBuf> {
    let path = repo.common.join("worktrees");
    if repo.common != repo.root.join(".git") {
        return Err(changed());
    }
    Ok(path)
}

impl Origin {
    pub(in crate::orchestration) fn observe(
        root: &Path,
        checkout: &Path,
        branch: &str,
        head: &str,
        exit: &ProcessExitProof,
    ) -> Result<Self> {
        if !exit.confirmed_exited
            || exit.liveness != LivenessState::ExitedReclaimed
            || !refs::oid(head)
            || !valid(root)
            || !valid(checkout)
        {
            return Err(changed());
        }
        reference(branch)?;
        let repo = Repo::open(root)?;
        let parent = identity(checkout.parent().ok_or_else(changed)?)?;
        let object = identity(checkout)?;
        let raw = WorktreeManager::run_safe_git(checkout, &["rev-parse", "--absolute-git-dir"])?;
        let path = Path::new(&raw).canonicalize().map_err(|_| changed())?;
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|v| refs::segment(v))
            .ok_or_else(changed)?;
        if path != admin_parent(&repo)?.join(name) || repo.root != root {
            return Err(changed());
        }
        let admin_id = identity(&path)?;
        Ok(Self {
            repo,
            checkout: checkout.to_owned(),
            branch: branch.into(),
            head: head.into(),
            parent,
            object,
            admin: name.to_owned(),
            admin_id,
        })
    }

    pub(in crate::orchestration) fn before_removal(&self) -> Result<()> {
        if identity(&self.checkout)? != self.object
            || identity(self.checkout.parent().ok_or_else(changed)?)? != self.parent
            || identity(&admin_parent(&self.repo)?.join(&self.admin))? != self.admin_id
        {
            return Err(changed());
        }
        self.repo.check()
    }

    pub(in crate::orchestration) fn record(
        &self,
        s: &OrchestrationStore,
        id: &str,
        intent: &str,
        complete: bool,
    ) -> Result<()> {
        let key = format!("{PREFIX}{id}");
        let binding = binding(s, id, intent, self)?;
        let existing = read(s, &key)?;
        let now = now_ms();
        if complete {
            let prev: Receipt =
                serde_json::from_value(existing.ok_or_else(changed)?).map_err(|_| changed())?;
            if prev.origin != *self || prev.binding != binding || prev.verified_at_ms.is_some() {
                return Err(changed());
            }
        } else if existing.is_some() {
            return Err(changed());
        }
        write(
            s,
            &key,
            &json!({"origin":self,"binding":binding,"verifiedAtMs":complete.then_some(now)}),
            now,
        )
    }

    pub(in crate::orchestration) fn forget(s: &OrchestrationStore, id: &str) -> Result<()> {
        if s.conn
            .execute(
                "DELETE FROM settings WHERE key=?1",
                [format!("{PREFIX}{id}")],
            )
            .map_err(|_| changed())?
            != 1
        {
            return Err(changed());
        }
        Ok(())
    }

    // This check performs no Git operation and may be repeated at the
    // database publication boundary. An offline parent is never absence.
    pub(in crate::orchestration) fn missing(&self) -> Result<()> {
        let parent = self.checkout.parent().ok_or_else(changed)?;
        if !valid(&self.checkout)
            || !valid(&self.repo.root)
            || !refs::segment(&self.admin)
            || self.object.is_empty()
            || self.admin_id.is_empty()
            || identity(parent)? != self.parent
            || identity(&self.repo.root)? != self.repo.location
            || digest(&(&self.repo.common, identity(&self.repo.common)?))? != self.repo.identity
        {
            return Err(changed());
        }
        let base = admin_parent(&self.repo)?;
        absent(&self.checkout)?;
        match base.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {
                identity(&base)?;
                absent(&base.join(&self.admin))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(changed()),
        }
        Ok(())
    }

    // Check all remaining linked registrations without asking Git to prune
    // any offline checkout. Reject ambiguous, unbounded or relative links.
    pub(super) fn registrations(&self) -> Result<()> {
        let base = admin_parent(&self.repo)?;
        let entries = match fs::read_dir(&base) {
            Ok(list) => list,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            _ => return Err(changed()),
        };
        identity(&base)?;
        let target = self.checkout.join(".git");
        let fold = |path: &Path| -> Result<String> {
            let raw =
                crate::orchestration::picker_input::normalized(path).map_err(|_| changed())?;
            Ok(raw
                .to_str()
                .ok_or_else(changed)?
                .replace('\\', "/")
                .to_lowercase())
        };
        let target = fold(&target)?;
        for (i, entry) in entries.enumerate() {
            if i >= 512 {
                return Err(changed());
            }
            let child = entry.map_err(|_| changed())?.path();
            identity(&child)?;
            let (file, meta) = regular_file(&child.join("gitdir")).map_err(|_| changed())?;
            if meta.len() > 4096 {
                return Err(changed());
            }
            let mut contents = String::new();
            file.take(4097)
                .read_to_string(&mut contents)
                .map_err(|_| changed())?;
            let path = Path::new(contents.trim_end_matches(['\r', '\n']));
            if contents.len() != meta.len() as usize
                || !valid(path)
                || !path.is_absolute()
                || path.components().any(|v| {
                    matches!(
                        v,
                        std::path::Component::ParentDir | std::path::Component::CurDir
                    )
                })
                || !path.ends_with(".git")
                || fold(path)? == target
            {
                return Err(changed());
            }
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        self.missing()?;
        self.registrations()?;
        self.repo.check()?;
        let name = reference(&self.branch)?;
        let listing = WorktreeManager::run_safe_git_raw(
            &self.repo.root,
            &[
                "for-each-ref",
                "--count=2",
                "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)%09%(worktreepath)",
                &name,
            ],
        )?;
        if !refs::oid(&self.head)
            || listing.trim_end_matches(['\r', '\n'])
                != format!("{name}\t{}\tcommit\t\t", self.head)
        {
            return Err(changed());
        }
        self.missing()
    }
}

fn binding(s: &OrchestrationStore, id: &str, intent: &str, origin: &Origin) -> Result<String> {
    let row:String=s.conn.query_row(
        "SELECT json_array(w.id,w.run_id,w.task_id,w.owner_dispatch_id,w.branch,w.base_commit,w.repo_root,
          w.worktree_path,w.setup_digest,w.created_at,d.epoch,d.attempt_seq,d.settled_at,c.updated_at)
         FROM worktrees w JOIN dispatches d ON d.id=w.owner_dispatch_id AND d.task_id=w.task_id
         JOIN tasks t ON t.id=d.task_id AND t.run_id=w.run_id
         JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id AND c.value_json=?2
         WHERE w.id=?1 AND d.state='settled' AND d.slot_held=0 AND d.settled_at IS NOT NULL
           AND w.repo_root=?3 AND w.worktree_path=?4 AND w.branch=?5",
         params![id,intent,origin.repo.root.to_str().ok_or_else(changed)?,
            origin.checkout.to_str().ok_or_else(changed)?,origin.branch],|r|r.get(0)
    ).map_err(|_|changed())?;
    digest(&(
        "worktree.cleanup.local.v1",
        s.generation(),
        row,
        intent,
        origin,
    ))
}

pub(super) fn load(s: &OrchestrationStore, id: &str, intent: &str) -> Result<Receipt> {
    let raw = read(s, &format!("{PREFIX}{id}"))?.ok_or_else(changed)?;
    let receipt: Receipt = serde_json::from_value(raw).map_err(|_| changed())?;
    if receipt.binding != binding(s, id, intent, &receipt.origin)? {
        return Err(changed());
    }
    Ok(receipt)
}
