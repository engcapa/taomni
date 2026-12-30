//! The supervisor owns this operation between provisioning and launch.
//! Record the attempt before any write. A lost receipt keeps the checkout
//! isolated even if an exact file happens to be present later.
use super::*;
use rustix::fs::{AtFlags, CWD, Mode, OFlags, ResolveFlags, linkat, openat, openat2};
use std::{
    fs::File,
    io::Write,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
};

struct Staged {
    root: File,
    identity: String,
    data: File,
}

impl Staged {
    fn new(path: &Path, body: &str) -> Result<Self> {
        let root = File::from(
            openat2(
                CWD,
                path,
                OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
                Mode::empty(),
                ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
            )
            .map_err(|_| denied())?,
        );
        let dir = root.metadata().map_err(|_| denied())?;
        let identity = format!("{}:{}", dir.dev(), dir.ino());
        if dir.uid() != unsafe { libc::geteuid() }
            || dir.mode() & 0o022 != 0
            || identity != source::dir_id(path)?
        {
            return Err(denied());
        }
        let mut data = File::from(
            openat(
                &root,
                ".",
                OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(|_| denied())?,
        );
        data.write_all(body.as_bytes())
            .and_then(|_| data.sync_all())
            .map_err(|_| changed())?;
        let meta = data.metadata().map_err(|_| changed())?;
        if meta.nlink() != 0
            || meta.len() != body.len() as u64
            || meta.mode() & 0o777 != 0o600
            || meta.dev() != dir.dev()
        {
            return Err(changed());
        }
        Ok(Self {
            root,
            identity,
            data,
        })
    }

    fn publish(&self, path: &Path, stamp: &Stamp, epoch: u64) -> Result<Stamp> {
        if source::dir_id(path)? != self.identity {
            return Err(changed());
        }
        // Publish only our live anonymous file descriptor. No source name
        // can be swapped, and linkat always refuses an existing destination.
        let descriptor = format!("/proc/self/fd/{}", self.data.as_raw_fd());
        linkat(
            CWD,
            descriptor.as_str(),
            &self.root,
            stamp.file.as_str(),
            AtFlags::SYMLINK_FOLLOW,
        )
        .map_err(|_| changed())?;
        self.root.sync_all().map_err(|_| changed())?;
        let ours = self.data.metadata().map_err(|_| changed())?;
        let placed = path
            .join(&stamp.file)
            .symlink_metadata()
            .map_err(|_| changed())?;
        let (target, _) = source::read(path, &stamp.file, epoch)?;
        if source::dir_id(path)? != self.identity
            || placed.dev() != ours.dev()
            || placed.ino() != ours.ino()
            || ours.nlink() != 1
            || target.sha256 != stamp.sha256
            || target.bytes != stamp.bytes
        {
            return Err(changed());
        }
        Ok(target)
    }
}

fn setting(s: &OrchestrationStore, name: &str) -> Result<Option<(String, i64)>> {
    s.conn
        .query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| changed())
}

fn paired(s: &OrchestrationStore, id: &str, decision: &str, raw: &str, at: i64) -> Result<()> {
    let valid:bool=s.conn.query_row(
        "SELECT COUNT(*)=1 AND SUM(actor='desktop:main' AND policy=?2 AND decision=?3 AND result=?4 AND created_at=?5)=1
         FROM audit_log WHERE operation_id=?1",
        params![id,POLICY,decision,raw,at],|r|r.get(0)).map_err(|_|changed())?;
    if valid { Ok(()) } else { Err(changed()) }
}

pub(super) fn approval(s: &OrchestrationStore, task: &str) -> Result<Option<Approval>> {
    let operation = hash(&(POLICY, s.generation(), task, "approved"))?;
    let Some((raw, at)) = setting(s, &key(task))? else {
        let incomplete: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
                [&operation],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        return if incomplete { Err(changed()) } else { Ok(None) };
    };
    let value: Approval = serde_json::from_str(&raw).map_err(|_| changed())?;
    if at != value.at
        || !is_id(&value.id, 64)
        || !is_id(&value.binding, 64)
        || json!(value).to_string() != raw
    {
        return Err(changed());
    }
    paired(s, &operation, "approved", &raw, at)?;
    Ok(Some(value))
}

fn marker(id: &str, decision: &str) -> String {
    format!("{POLICY}.{decision}.{id}")
}

fn record(s: &OrchestrationStore, id: &str, decision: &str, binding: &str, now: i64) -> Result<()> {
    let operation = hash(&(POLICY, s.generation(), id, decision))?;
    let raw = json!({"binding":binding,"operation":operation}).to_string();
    if s.conn.is_autocommit() {
        return Err(changed());
    }
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![marker(id, decision), raw, now],
        )
        .map_err(|_| changed())?;
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(?1,'desktop:main',?2,?3,?4,?5)",
            params![operation, POLICY, decision, raw, now],
        )
        .map_err(|_| changed())?;
    exact(s, id, decision, binding, now)
}

fn exact(
    s: &OrchestrationStore,
    id: &str,
    decision: &str,
    binding: &str,
    latest: i64,
) -> Result<()> {
    let operation = hash(&(POLICY, s.generation(), id, decision))?;
    let (raw, at) = setting(s, &marker(id, decision))?.ok_or_else(changed)?;
    if at > latest || raw != json!({"binding":binding,"operation":operation}).to_string() {
        return Err(changed());
    }
    paired(s, &operation, decision, &raw, at)
}

fn intent(s: &OrchestrationStore, id: &str, approval: &Approval) -> Result<String> {
    let owner:String=s.conn.query_row(
        "SELECT json_array(id,run_id,task_id,owner_dispatch_id,repo_root,worktree_path,branch,base_commit,setup_digest,created_at)
         FROM worktrees WHERE id=?1 AND quarantined=0",[id],|r|r.get(0)).map_err(|_|changed())?;
    hash(&(POLICY, s.generation(), owner, approval))
}

struct Transfer<'a> {
    review: Review,
    approval: Approval,
    checkout: &'a ProvisionedWorktree,
    dispatch: &'a str,
}

impl Transfer<'_> {
    fn check(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
    ) -> Result<(String, String)> {
        let t = self.checkout;
        let r = &self.review;
        let now = now_ms();
        r.authority(owner, now)?;
        let live = owner.worktree_inputs.get(&self.approval.id)?;
        if self.approval.binding != live.binding(&self.approval.id)?
            || approval(s, &r.plan.task)?.as_ref() != Some(&self.approval)
            || self.approval.binding != r.binding(&self.approval.id)?
            || self.approval.at < r.started
            || t.base_commit != r.plan.commit
            || r.plan.root != t.repo_root
            || t.setup_config.as_ref().map(|(_, d)| d) != Some(&r.catalog.config)
            || !t
                .worktree_path
                .ends_with(Path::new(&r.plan.run).join(self.dispatch))
            || t.worktree_path.starts_with(&t.repo_root)
            || t.repo_root.starts_with(&t.worktree_path)
            || !t.copied_ignored.is_empty()
        {
            return Err(changed());
        }
        if self.approval.generated != super::setup::verified(s, r)? {
            return Err(changed());
        }
        let bound:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM worktrees WHERE id=?1 AND worktree_path=?2 AND branch=?3 AND setup_digest=?4)",
            params![t.worktree_id,t.worktree_path.to_str(),t.branch,r.catalog.config],|row|row.get(0)).map_err(|_|changed())?;
        if !bound {
            return Err(changed());
        }
        let grant = r
            .plan
            .active(s, self.dispatch, &t.worktree_id, self.approval.at, now)?;
        Ok((intent(s, &t.worktree_id, &self.approval)?, grant))
    }

    fn verify_checkout(&self) -> Result<()> {
        let t = self.checkout;
        let path = &t.worktree_path;
        let r = &self.review;
        let config = configuration(path)?.ok_or_else(changed)?;
        if t.setup_config.as_ref() != Some(&config)
            || config.1 != r.catalog.config
            || WorktreeManager::run_safe_git(path, &["rev-parse", "--verify", "HEAD"])
                .map_err(|_| changed())?
                != r.plan.commit
        {
            return Err(changed());
        }
        crate::orchestration::worktree_mgr::verify_linked_checkout(&t.repo_root, path, &t.branch)
            .map_err(|_| changed())?;
        if r.generated.is_none() {
            source::ignored(&t.repo_root, &r.selected.file, true)?;
        } else {
            source::ignored(&t.repo_root, &r.selected.file, false)?;
            super::setup::check_declaration(r, &config.0)?;
        }
        source::ignored(path, &r.selected.file, false)?;
        if !ScopedRoot::new_exact_unix(path)
            .and_then(|root| root.absent_leaf_exact_unix(&r.selected.file))
            .unwrap_or(false)
        {
            return Err(changed());
        }
        r.verify_source()
    }

    fn deliver(self, owner: &OrchestrationService) -> Result<String> {
        let r = &self.review;
        let wt = &self.checkout.worktree_id;
        let path = &self.checkout.worktree_path;
        let target = source::dir_id(path)?;
        let binding = owner.commit_admitted(COMMAND, r.epoch, |s| {
            let binding = self.check(owner, s)?;
            record(s, wt, "started", &binding.0, now_ms())?;
            Ok(binding)
        })?;
        self.verify_checkout()?;
        let body = r.bytes()?;
        let stamp = r.selected.clone();
        r.authority(owner, now_ms())?;
        let draft = Staged::new(path, &body)?;
        if target != draft.identity {
            return Err(changed());
        }
        self.verify_checkout()?;
        let mut fence = None;
        owner.commit(|s| {
            if binding != self.check(owner, s)? {
                return Err(changed());
            }
            exact(s, wt, "started", &binding.0, now_ms())?;
            if setting(s, &marker(wt, "copied"))?.is_some() {
                return Err(changed());
            }
            r.verify_source()?;
            fence = Some(owner.authority_guard(COMMAND, r.epoch)?);
            r.authority(owner, now_ms())?;
            owner.worktree_inputs.remove(&self.approval.id)?;
            let published = draft.publish(path, &stamp, r.epoch)?;
            let receipt = match &self.approval.generated {
                Some(operation) => hash(&(&binding.0, operation, &published))?,
                None => hash(&(&binding.0, &stamp, &published))?,
            };
            record(s, wt, "copied", &receipt, now_ms())
        })?;
        drop(fence);
        Ok(stamp.file)
    }
}

pub(in crate::orchestration) fn prepare(
    manager: &WorktreeManager,
    owner: &OrchestrationService,
    claim: &ClaimedDispatch,
    managed: bool,
    checkout: Option<&mut ProvisionedWorktree>,
) -> Result<()> {
    let decision = {
        let s = owner.store_guard()?;
        approval(&s, &claim.task_id)?
    };
    let Some(approval) = decision else {
        return Ok(());
    };
    if !managed || claim.attempt_seq != 1 || claim.resumed || claim.epoch != 1 {
        return Err(denied());
    }
    let t = checkout.ok_or_else(changed)?;
    let lock = manager.lock_for_repo(&t.repo_root);
    let _held = lock.lock().map_err(|_| changed())?;
    let result = (|| {
        let review = owner.worktree_inputs.get(&approval.id)?;
        if review.plan.run != claim.run_id || review.plan.task != claim.task_id {
            return Err(denied());
        }
        Transfer {
            review,
            approval,
            checkout: t,
            dispatch: &claim.dispatch_id,
        }
        .deliver(owner)
    })();
    match result {
        Ok(name) => {
            t.copied_ignored.push(name);
            Ok(())
        }
        Err(error) => {
            manager.quarantine_worktree(owner, &t.worktree_id);
            Err(error)
        }
    }
}

pub(in crate::orchestration::worktree_mgr::inputs) fn copied(
    s: &OrchestrationStore,
    id: &str,
    repo: &Path,
    checkout: &Path,
    config: Option<&str>,
    ignored: &[u8],
) -> Result<bool> {
    let began = setting(s, &marker(id, "started"))?.is_some();
    let published = setting(s, &marker(id, "copied"))?.is_some();
    if ignored.is_empty() || !began || !published {
        return Ok(ignored.is_empty() && !began && !published);
    }
    let paths =
        crate::orchestration::checkpoint_git::parse_nul_paths(ignored).map_err(|_| changed())?;
    let [name] = paths.as_slice() else {
        return Ok(false);
    };
    let task:String=s.conn.query_row("SELECT task_id FROM worktrees WHERE id=?1 AND repo_root=?2 AND worktree_path=?3 AND setup_digest=?4",
        params![id,repo.to_str(),checkout.to_str(),config],|row|row.get(0)).map_err(|_|changed())?;
    let approved = approval(s, &task)?.ok_or_else(changed)?;
    let (cfg, digest) = configuration(checkout)?.ok_or_else(changed)?;
    if Some(digest.as_str()) != config {
        return Ok(false);
    }
    let binding = intent(s, id, &approved)?;
    exact(s, id, "started", &binding, now_ms())?;
    let (target, _) = source::read(checkout, name, 0)?;
    if let Some(op) = &approved.generated {
        if !super::setup::reclaim(s, op, &cfg, &target)? {
            return Ok(false);
        }
        exact(s, id, "copied", &hash(&(&binding, op, &target))?, now_ms())?;
        return Ok(true);
    }
    if !cfg.copy_ignored.contains(name) {
        return Ok(false);
    }
    let (source, _) = source::read(repo, name, 0)?;
    if source.sha256 != target.sha256 || source.bytes != target.bytes {
        return Ok(false);
    }
    exact(
        s,
        id,
        "copied",
        &hash(&(&binding, &source, &target))?,
        now_ms(),
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Fixture, NAME, SECOND, TEXT, put};
    use super::*;

    #[test]
    fn r676_no_ignored_copy_is_disposable_based_on_configuration_or_identical_bytes_alone() {
        let f = Fixture::new();
        f.submit().unwrap();
        let (_, id, root) = f.claim();
        let check = |paths: &[u8]| {
            let s = f.owner.store_guard().unwrap();
            copied(
                &s,
                &id,
                &f.plan.root,
                &root,
                Some(&f.item.catalog.config),
                paths,
            )
            .unwrap_or(false)
        };
        let ignored = format!("{NAME}\0");
        assert!(check(b""));
        put(&root, NAME, TEXT);
        assert!(!check(ignored.as_bytes()));
        let proof = f
            .owner
            .commit(|s| {
                let a = approval(s, &f.plan.task)?.unwrap();
                let receipt = intent(s, &id, &a)?;
                record(s, &id, "started", &receipt, now_ms())?;
                Ok(receipt)
            })
            .unwrap();
        assert!(!check(b""));
        assert!(!check(ignored.as_bytes()));
        let stamp = source::read(&root, NAME, 0).unwrap().0;
        let signature = hash(&(&proof, &f.item.selected, &stamp)).unwrap();
        f.owner
            .commit(|s| record(s, &id, "copied", &signature, now_ms()))
            .unwrap();
        assert!(check(ignored.as_bytes()));
        assert!(!check(b""));
        assert!(!check(format!("{NAME}\0{SECOND}\0").as_bytes()));
        assert!(!check(format!("{SECOND}\0").as_bytes()));
        assert!(!check(format!("{NAME}\0{NAME}\0").as_bytes()));
        f.set("DELETE FROM audit_log WHERE policy='worktree.input.v1' AND decision='copied'");
        assert!(!check(ignored.as_bytes()));
    }

    #[test]
    fn r676_a_late_same_length_edit_or_identical_replacement_invalidates_the_copy_receipt() {
        for fault in ["source", "target", "intent", "approval", "config", "owner"] {
            let f = Fixture::new();
            f.submit().unwrap();
            let (_, id, root) = f.claim();
            let ignored = format!("{NAME}\0");
            put(&root, NAME, TEXT);
            let stamp = source::read(&root, NAME, 0).unwrap().0;
            f.owner
                .commit(|s| {
                    let a = approval(s, &f.plan.task)?.unwrap();
                    let start = intent(s, &id, &a)?;
                    record(s, &id, "started", &start, now_ms())?;
                    record(
                        s,
                        &id,
                        "copied",
                        &hash(&(&start, &f.item.selected, &stamp))?,
                        now_ms(),
                    )
                })
                .unwrap();
            let safe = || {
                copied(
                    &f.owner.store_guard().unwrap(),
                    &id,
                    &f.plan.root,
                    &root,
                    Some(&f.item.catalog.config),
                    ignored.as_bytes(),
                )
                .unwrap_or(false)
            };
            assert!(safe());
            match fault{
                "source"|"target"=>{
                    let folder=if fault=="source"{ &f.plan.root }else{ &root };
                    std::fs::rename(folder.join(NAME),folder.join("changed")).unwrap();
                    put(folder,NAME,TEXT);
                },
                "intent"=>f.set("DELETE FROM settings WHERE key GLOB 'worktree.input.v1.started.*'"),
                "approval"=>f.set("DELETE FROM audit_log WHERE policy='worktree.input.v1' AND decision='approved'"),
                "config"=>std::fs::write(root.join(CONFIG),r#"{"setup":[],"copyIgnored":["local.sample"]}"#).unwrap(),
                "owner"=>f.set("UPDATE worktrees SET owner_dispatch_id='foreign'"),
                _=>unreachable!(),
            }
            assert!(!safe(), "{fault}");
            assert_eq!(std::fs::read_to_string(root.join(NAME)).unwrap(), TEXT);
        }
    }
}
