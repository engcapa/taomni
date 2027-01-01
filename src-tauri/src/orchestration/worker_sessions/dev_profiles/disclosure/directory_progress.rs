//! Keep one bounded checkpoint alongside the individual page witnesses.
//! Losing the last page used to leave a shorter, apparently valid prefix.
//! This checks consistency with the local receipt, not receipt by the Worker.
use super::*;
use rusqlite::params;

const POLICY: &str = "worker.session.public-directory.progress.v1";

#[derive(Serialize)]
struct Approval {
    operation: String,
    generation: String,
    task: String,
    dispatch: String,
    epoch: i64,
    target_digest: String,
    created: i64,
    expires: i64,
}

struct Progress {
    approval: Approval,
    state: String,
    updated: i64,
    confirmed: bool,
    stored: Option<String>,
}

impl Progress {
    fn read(s: &OrchestrationStore, id: &str) -> Result<Self> {
        if !uuid(id) {
            return Err(denied());
        }
        s.conn
            .query_row(
                "SELECT r.generation,r.task_id,r.dispatch_id,r.epoch,r.target_digest,
                    r.started_at,r.expires_at,r.state,r.updated_at,
                (SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main'
                    AND a.policy=?3 AND a.decision='confirmed' AND a.result=r.state
                    AND a.created_at=r.started_at THEN 1 END)=1
                 FROM audit_log a WHERE a.operation_id=r.operation_id),
                (SELECT max(CASE WHEN p.actor='desktop:main' AND p.policy=?4
                    AND p.decision='bound' AND p.created_at=r.started_at
                    AND length(CAST(p.result AS BLOB))=66 THEN p.result END)
                 FROM audit_log p WHERE p.operation_id=?5 HAVING count(*)=1)
             FROM worker_session_receipts r WHERE r.operation_id=?1 AND r.action=?2",
                params![
                    id,
                    PUBLIC_DIRECTORY,
                    Scope::PublicDirectory.policy(),
                    POLICY,
                    key(id)
                ],
                |r| {
                    Ok(Self {
                        approval: Approval {
                            operation: id.into(),
                            generation: r.get(0)?,
                            task: r.get(1)?,
                            dispatch: r.get(2)?,
                            epoch: r.get(3)?,
                            target_digest: r.get(4)?,
                            created: r.get(5)?,
                            expires: r.get(6)?,
                        },
                        state: r.get(7)?,
                        updated: r.get(8)?,
                        confirmed: r.get(9)?,
                        stored: r.get(10)?,
                    })
                },
            )
            .map_err(|_| denied())
    }

    fn checkpoint(&self, limit: usize, pages: &[Stamp], claimed: bool) -> Result<String> {
        if !(1..=MAX_PAGES).contains(&limit) || pages.len() > limit || claimed && pages.is_empty() {
            return Err(denied());
        }
        // The salted target already commits to all ordered sources, purposes
        // and handles. Persist only a page ceiling and the aggregate digest.
        let hash = digest(&(
            POLICY,
            &self.approval,
            PAGE,
            limit,
            pages,
            claimed.then_some(self.updated),
        ))?;
        Ok(format!("{limit}.{hash}"))
    }

    fn checked_pages(&self, s: &OrchestrationStore, limit: Option<usize>) -> Result<Vec<Stamp>> {
        let approval = &self.approval;
        let stored = self.stored.as_deref().ok_or_else(denied)?;
        let bound = stored
            .split_once('.')
            .and_then(|(n, _)| n.parse::<usize>().ok())
            .ok_or_else(denied)?;
        if !self.confirmed
            || limit.is_some_and(|expected| expected != bound)
            || !(approval.created..=now_ms()).contains(&self.updated)
            || approval.expires <= approval.created
        {
            return Err(denied());
        }
        let pages = journal(s, &approval.operation, approval.created, approval.expires)?;
        let claimed = self.state == "consumed";
        let valid_state = match self.state.as_str() {
            "ready" => {
                self.updated < approval.expires
                    && pages.first().is_none_or(|first| first.at >= self.updated)
            }
            "consumed" | "revoked" | "expired" => {
                (!claimed || self.updated < approval.expires)
                    && pages.last().is_none_or(|last| last.at <= self.updated)
            }
            "reading" | "cancelling" | "cancelled" | "interrupted" | "failed" | "unconfirmed" => {
                pages.is_empty()
            }
            _ => false,
        };
        if !valid_state || stored != self.checkpoint(bound, &pages, claimed)? {
            return Err(denied());
        }
        Ok(pages)
    }
}

fn key(id: &str) -> String {
    format!("directory.progress.{id}")
}

pub(super) fn open(s: &OrchestrationStore, id: &str, limit: usize) -> Result<()> {
    // Called during reservation, before the shared owner audit row is added.
    let initial = Progress::read(s, id)?;
    if s.conn.is_autocommit() || initial.state != "reading" {
        return Err(denied());
    }
    let result = initial.checkpoint(limit, &[], false)?;
    let changed = s
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         VALUES(?1,'desktop:main',?2,'bound',?3,?4)",
            params![key(id), POLICY, result, initial.approval.created],
        )
        .map_err(|_| denied())?;
    if changed != 1 || Progress::read(s, id)?.stored.as_ref() != Some(&result) {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn advance(
    s: &OrchestrationStore,
    id: &str,
    limit: usize,
    pages: &[Stamp],
    claimed: bool,
) -> Result<()> {
    let current = Progress::read(s, id)?;
    if s.conn.is_autocommit()
        || !current.confirmed
        || pages.is_empty()
        || current.state != if claimed { "consumed" } else { "ready" }
    {
        return Err(denied());
    }
    let prior = if claimed {
        pages
    } else {
        &pages[..pages.len() - 1]
    };
    let before = current.checkpoint(limit, prior, false)?;
    let after = current.checkpoint(limit, pages, claimed)?;
    if current.stored.as_ref() != Some(&before) {
        return Err(denied());
    }
    let changed = s
        .conn
        .execute(
            "UPDATE audit_log SET result=?1 WHERE operation_id=?2 AND policy=?3 AND result=?4",
            params![after, key(id), POLICY, before],
        )
        .map_err(|_| denied())?;
    if changed != 1 {
        return Err(denied());
    }
    // Re-read the entire sequence before committing. A failed write cannot
    // repair missing evidence or mint a shorter valid journal.
    let next = Progress::read(s, id)?;
    if next.stored.as_ref() != Some(&after) || next.checked_pages(s, Some(limit))? != pages {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn verified(
    s: &OrchestrationStore,
    id: &str,
    limit: Option<usize>,
) -> Result<Vec<Stamp>> {
    Progress::read(s, id)?.checked_pages(s, limit)
}
