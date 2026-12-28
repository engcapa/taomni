//! Review one saved original or the edited copy retained by a completed
//! undo. Neither a caller path nor a matching hash by itself grants access.
use super::*;
use crate::orchestration::provider_private::private_directory;
use crate::viewer::paths::{ScopedRegularFileStat, ScopedRoot};
use std::{os::unix::fs::MetadataExt, path::Path};

pub(super) struct Record {
    pub id: String,
    pub raw: String,
    pub updated: i64,
    pub task: String,
    dispatch: String,
    tree: String,
    retired: Option<String>,
}

pub(super) fn records(store: &OrchestrationStore, run: &str, after: &str) -> Result<Vec<Record>> {
    let mut query = store
        .conn
        .prepare(
            "SELECT SUBSTR(s.key,LENGTH('document.undo.v1.')+1),s.value_json,s.updated_at,
                t.id,d.id,w.worktree_path,c.value_json
         FROM settings s
         JOIN dispatches d ON d.id=json_extract(s.value_json,'$.history.dispatch')
         JOIN tasks t ON t.id=d.task_id AND t.run_id=?1
         JOIN worktrees w ON w.owner_dispatch_id=d.id AND w.run_id=t.run_id AND w.task_id=t.id
         LEFT JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
         WHERE s.key GLOB 'document.undo.v1.*' AND s.key>'document.undo.v1.'||?2
           AND d.state='settled' AND d.settled_at IS NOT NULL AND d.slot_held=0
           AND json_extract(s.value_json,'$.history.generation')=?3
           AND w.quarantined=0 AND (SELECT COUNT(*) FROM worktrees WHERE owner_dispatch_id=d.id)=1
         ORDER BY s.key LIMIT ?4",
        )
        .map_err(|_| stale())?;
    query
        .query_map(
            params![run, after, store.generation(), LIMIT as i64 + 1],
            |r| {
                Ok(Record {
                    id: r.get(0)?,
                    raw: r.get(1)?,
                    updated: r.get(2)?,
                    task: r.get(3)?,
                    dispatch: r.get(4)?,
                    tree: r.get(5)?,
                    retired: r.get(6)?,
                })
            },
        )
        .map_err(|_| stale())?
        .collect::<rusqlite::Result<_>>()
        .map_err(|_| stale())
}

pub(super) struct Copy {
    dir: ScopedRoot,
    name: String,
    other: String,
    stage: String,
    ticket: Ticket,
    pub state: &'static str,
    pub basis: String,
    pub fingerprint: String,
    pub bytes: Option<u64>,
    pub intent: Option<String>,
}

fn absent(dir: &ScopedRoot, name: &str) -> Result<bool> {
    dir.absent_leaf_exact_unix(name).map_err(|_| stale())
}

fn wanted(t: &Ticket) -> &Identity {
    if t.completed { &t.written } else { &t.saved }
}

fn check_file(dir: &ScopedRoot, name: &str, ticket: &Ticket) -> Result<ScopedRegularFileStat> {
    let before = dir
        .stat_regular_leaf_exact_unix(name)
        .map_err(|_| stale())?;
    let meta = dir
        .open(name)
        .and_then(|f| f.metadata().map_err(|e| e.to_string()))
        .map_err(|_| stale())?;
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o7000 != 0
        || &identity(dir, name)? != wanted(ticket)
        || dir
            .stat_regular_leaf_exact_unix(name)
            .map_err(|_| stale())?
            != before
    {
        return Err(stale());
    }
    Ok(before)
}

impl Record {
    pub(super) fn ticket(&self) -> Result<Ticket> {
        let ticket: Ticket = serde_json::from_str(&self.raw).map_err(|_| stale())?;
        let loc = ticket.history.as_ref().ok_or_else(stale)?;
        if !valid_id(&self.id)
            || !valid_name(&ticket.name)
            || loc.dispatch != self.dispatch
            || loc.binding.is_empty()
            || loc.created <= 0
            || self.updated < loc.created
            || !Path::new(&self.tree).is_absolute()
        {
            return Err(stale());
        }
        Ok(ticket)
    }

    fn verify_checkout(&self, profile: &Path, ticket: &Ticket, generation: &str) -> Result<()> {
        let loc = ticket.history.as_ref().ok_or_else(stale)?;
        if loc.generation != generation {
            return Err(stale());
        }
        if let Some(raw) = &self.retired {
            let marker: Value = serde_json::from_str(raw).map_err(|_| stale())?;
            if marker["dispatch"] != self.dispatch
                || marker["state"] != "removed"
                || marker["generation"] != generation
                || !marker["id"].as_str().is_some_and(valid_id)
                || !marker["fingerprint"]
                    .as_str()
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                || !matches!(Path::new(&self.tree).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(stale());
            }
        } else {
            // An existing checkout must still contain the exact version that
            // would remain after this action. Never collect a staged undo.
            let args = json!({"worktreeRoot":self.tree,"path":loc.relative});
            let target = super::super::target(profile, &args, &loc.binding)?;
            let remaining = if ticket.completed {
                &ticket.saved
            } else {
                &ticket.written
            };
            if ticket.scope != target.scope || &identity(&target.parent, &target.leaf)? != remaining
            {
                return Err(stale());
            }
        }
        Ok(())
    }

    pub(super) fn locate(&self, context: &Context<'_>, store: &OrchestrationStore) -> Result<Copy> {
        let ticket = self.ticket()?;
        self.verify_checkout(context.profile, &ticket, store.generation())?;
        let path = context.profile.join("document-undo");
        if path.starts_with(&self.tree) || Path::new(&self.tree).starts_with(&path) {
            return Err(stale());
        }
        private_directory(&path)?;
        let dir = ScopedRoot::new_exact_unix(&path).map_err(|_| stale())?;
        let root = path.symlink_metadata().map_err(|_| stale())?;
        let basis = digest(json!([
            context.run,
            store.generation(),
            self.id,
            self.raw,
            self.updated,
            self.task,
            self.dispatch,
            self.tree,
            self.retired,
            root.dev(),
            root.ino()
        ]));
        let intent = setting(store, &intent_key(&self.id))?
            .map(|stored| {
                if stored["basis"] != basis || stored["id"].as_str().is_none_or(|s| !valid_id(s)) {
                    return Err(stale());
                }
                Ok(stored["id"].as_str().ok_or_else(stale)?.to_owned())
            })
            .transpose()?;
        let saved = ticket.name.clone();
        let recovery = format!(".taomni-recover-{}", self.id);
        let (name, other) = if ticket.completed {
            (recovery, saved)
        } else {
            (saved, recovery)
        };
        let stage = format!(".taomni-expire-{}", self.id);
        // Any third location, missing publication evidence, or unexpected
        // recovery file preserves every copy without a destructive option.
        if !absent(&dir, &other)? {
            return Err(stale());
        }
        let (state, stat) = match (absent(&dir, &name)?, absent(&dir, &stage)?) {
            (false, true) => ("available", Some(check_file(&dir, &name, &ticket)?)),
            (true, false) if intent.is_some() => {
                ("staged", Some(check_file(&dir, &stage, &ticket)?))
            }
            (true, true) if intent.is_some() => ("missing", None),
            _ => return Err(stale()),
        };
        if !dir.is_current_exact_unix().unwrap_or(false) {
            return Err(stale());
        }
        // Include ctime and mtime in the one-use, instance-local preview.
        let fingerprint = digest(json!([basis, state, format!("{stat:?}")]));
        Ok(Copy {
            dir,
            name,
            other,
            stage,
            ticket,
            state,
            basis,
            fingerprint,
            bytes: stat.as_ref().map(ScopedRegularFileStat::size_bytes),
            intent,
        })
    }
}

impl Copy {
    pub(super) fn apply(&self) -> Result<&'static str> {
        private_directory(&self.dir.path)?;
        if !self.dir.is_current_exact_unix().unwrap_or(false) || !absent(&self.dir, &self.other)? {
            return Err(stale());
        }
        if self.state == "missing" {
            if !absent(&self.dir, &self.name)? || !absent(&self.dir, &self.stage)? {
                return Err(stale());
            }
            // A previous unlink may have succeeded. No new file operation
            // and no claim of successful deletion on missing evidence.
            return Ok("absenceRecorded");
        }
        if self.state == "available" {
            check_file(&self.dir, &self.name, &self.ticket)?;
            self.dir
                .rename_into(&self.name, &self.dir, &self.stage)
                .map_err(|_| stale())?;
        }
        #[cfg(test)]
        super::tests::hosted::cut(&self.dir.path, "staged");
        let staged = check_file(&self.dir, &self.stage, &self.ticket).map_err(|_| unknown())?;
        if !absent(&self.dir, &self.name)? || !absent(&self.dir, &self.other)? {
            return Err(unknown());
        }
        private_directory(&self.dir.path)?;
        self.dir
            .expire_staged_leaf_exact_unix(&self.stage, &staged)
            .map_err(|_| unknown())?;
        #[cfg(test)]
        super::tests::hosted::cut(&self.dir.path, "missing");
        Ok("removed")
    }
}
