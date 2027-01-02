//! Only persisted snapshots are compared. A worktree path identifies a
//! checkout, not the repository shared by successive attempts.
use super::{DiffLineEntry, OrchestrationError, OrchestrationStore, params, store_err};

pub(in crate::orchestration) fn next_revision(
    store: &OrchestrationStore,
    task: &str,
) -> Result<u32, OrchestrationError> {
    let last: Option<u32> = store
        .conn
        .query_row(
            "SELECT MAX(revision) FROM review_snapshots WHERE task_id=?1",
            [task],
            |r| r.get(0),
        )
        .map_err(|e| store_err("read review revision", e))?;
    last.unwrap_or(0).checked_add(1).ok_or_else(|| {
        OrchestrationError::new(super::ErrorCode::Conflict, false, "orch.error.previewStale")
    })
}

pub(in crate::orchestration) fn modified(raw: &str) -> Option<Vec<String>> {
    let entries: Vec<DiffLineEntry> = serde_json::from_str(raw).ok()?;
    let mut out = Vec::new();
    for entry in entries {
        match entry.kind.as_str() {
            // A replacement has a deletion and addition at the same number.
            "del" => continue,
            "ctx" | "add" if entry.line == out.len() + 1 => out.push(entry.text),
            _ => return None,
        }
    }
    Some(out)
}

// A missing side remains the original modified-side wire. Do not accept
// null, file-wide, or arbitrary strings as line-selection modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::orchestration) enum Side {
    Base,
    #[default]
    Modified,
}

impl Side {
    pub(in crate::orchestration) fn read(raw: &str) -> Option<Self> {
        match raw {
            "base" => Some(Self::Base),
            "modified" => Some(Self::Modified),
            _ => None,
        }
    }

    pub(in crate::orchestration) fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Modified => "modified",
        }
    }

    pub(in crate::orchestration) fn lines(self, raw: &str) -> Option<Vec<String>> {
        match self {
            Self::Modified => modified(raw),
            Self::Base => {
                let entries: Vec<DiffLineEntry> = serde_json::from_str(raw).ok()?;
                let mut out = Vec::new();
                for entry in entries {
                    match entry.kind.as_str() {
                        "add" if entry.base_line.is_none() => continue,
                        "ctx" | "del" if entry.base_line == Some(out.len() + 1) => {
                            out.push(entry.text);
                        }
                        _ => return None,
                    }
                }
                Some(out)
            }
        }
    }

    pub(in crate::orchestration) fn snippet(
        self,
        raw: &str,
        start: i64,
        end: i64,
    ) -> Option<String> {
        if start < 1 || end < start {
            return None;
        }
        let lines = self.lines(raw)?;
        Some(
            lines
                .get(usize::try_from(start - 1).ok()?..usize::try_from(end).ok()?)?
                .join("\n"),
        )
    }
}

pub(in crate::orchestration) fn snippet(raw: &str, start: i64, end: i64) -> Option<String> {
    Side::Modified.snippet(raw, start, end)
}

pub(in crate::orchestration) fn same_file(
    store: &OrchestrationStore,
    task: &str,
    prior: &str,
    current: &str,
) -> Result<bool, OrchestrationError> {
    // No path inference from names, similar text, timestamps, or identical
    // commits in different repositories. A rename must have one predecessor.
    store.conn.query_row(
        "SELECT EXISTS(
          SELECT 1 FROM review_snapshots p JOIN review_snapshots c ON c.task_id=p.task_id
          WHERE p.task_id=?1 AND p.snapshot_id=?2 AND c.snapshot_id=?3
            AND p.revision>0 AND p.revision<c.revision
            AND p.base_commit=c.base_commit AND length(c.base_commit)>0
            AND length(p.repo_root)>0 AND length(c.repo_root)>0
            AND length(c.file_path)>0 AND length(p.file_path)>0
            AND NOT EXISTS(SELECT 1 FROM review_snapshots other WHERE other.task_id=p.task_id
                AND other.revision IN (p.revision,c.revision) AND other.snapshot_id NOT IN (?2,?3))
            AND (p.file_path=c.file_path OR (c.old_path=p.file_path AND NOT EXISTS(
                SELECT 1 FROM review_snapshots other WHERE other.task_id=p.task_id
                AND other.revision>p.revision AND other.revision<c.revision
                AND other.old_path=p.file_path AND other.file_path<>c.file_path)))
            AND (p.repo_root=c.repo_root OR (
              SELECT COUNT(*)=1 FROM worktrees a JOIN worktrees b ON a.task_id=b.task_id AND a.run_id=b.run_id
              JOIN tasks t ON t.id=a.task_id AND t.run_id=a.run_id
              JOIN dispatches x ON x.id=a.owner_dispatch_id AND x.task_id=t.id
              JOIN dispatches y ON y.id=b.owner_dispatch_id AND y.task_id=t.id
              WHERE a.task_id=p.task_id AND a.repo_root=b.repo_root AND length(a.repo_root)>0
                AND a.worktree_path=p.repo_root AND b.worktree_path=c.repo_root
                AND a.base_commit=p.base_commit AND b.base_commit=c.base_commit
                AND a.quarantined=0 AND b.quarantined=0 AND x.attempt_seq<y.attempt_seq
            )))",params![task,prior,current],|r|r.get(0)
    ).map_err(|e|store_err("check review source",e))
}

impl OrchestrationStore {
    /// A managed capture has no caller-supplied remapFromSnapshotId. Only
    /// revisit the preceding snapshot of this file. Consecutive files from
    /// one preservation pass must never be used to remap each other.
    pub(in crate::orchestration) fn preserve_review_anchors(
        &mut self,
        snapshot: &super::CapturedDiffSnapshot,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        use rusqlite::OptionalExtension;
        let prior: Option<String> = self
            .conn
            .query_row(
                "SELECT p.snapshot_id FROM review_snapshots p
             WHERE p.task_id=?1 AND p.file_path=?2 AND p.revision<?3
             ORDER BY p.revision DESC,p.created_at DESC LIMIT 1",
                params![snapshot.task_id, snapshot.file_path, snapshot.revision],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("locate preceding review", e))?;
        let Some(prior) = prior else {
            return Ok(());
        };
        let active:bool=self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM reviews WHERE task_id=?1 AND snapshot_id=?2 AND state IN ('draft','sent'))",
            params![snapshot.task_id,prior],|r|r.get(0)
        ).map_err(|e|store_err("check preceding annotations",e))?;
        if active {
            self.remap_reviews_to_snapshot(&snapshot.task_id, &prior, &snapshot.snapshot_id, now)?;
        }
        Ok(())
    }
}
