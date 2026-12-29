//! Short-lived, main-window-only observations of the existing PR watch.
//! Automatic observations retain no comment text. Only the separate
//! manual feedback review can disclose an eligible private excerpt.
use super::{Failure, Watch};
use crate::orchestration::{
    admission,
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    domain_auth,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

mod feedback;
pub(super) use feedback::Feedback;
pub(super) mod manual;
mod summary;
pub(super) use summary::{Pages, Summary};
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, OrchestrationError>;
const PAGE: usize = 16;
const KEEP: usize = 32;
const MAX_AGE: i64 = 120_000;
const COMMAND: &str = "pr.watch";

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

struct Item {
    epoch: u64,
    head: String,
    at: i64,
    revision: i64,
    ticket: String,
    summary: Summary,
}

#[derive(Default)]
pub(in crate::orchestration) struct Reports(
    Mutex<BTreeMap<String, Item>>,
    pub(super) manual::Engine,
);

impl Reports {
    pub(in crate::orchestration) fn revoke(&self) {
        self.1.revoke();
        if let Ok(mut rows) = self.0.lock() {
            rows.clear();
        }
    }

    // Called after COMMIT, while the primary's store guard is still live.
    // Never expose a network reply for a failed CAS or a previous epoch.
    pub(super) fn publish(
        &self,
        service: &OrchestrationService,
        watch: &Watch,
        revision: Option<i64>,
        snapshot: Option<Summary>,
        epoch: u64,
        at: i64,
    ) {
        let Ok(_permit) = service.authority_guard(COMMAND, epoch) else {
            return;
        };
        let Ok(mut map) = self.0.lock() else {
            return;
        };
        map.remove(&watch.key);
        let (Some(revision), Some(summary)) = (revision, snapshot) else {
            return;
        };
        if !service.is_primary_writer() || revision <= watch.revision || at <= 0 {
            return;
        }
        map.retain(|_, v| v.epoch == epoch && at.saturating_sub(v.at) < MAX_AGE);
        if map.len() >= KEEP
            && let Some(key) = map.iter().min_by_key(|(_, v)| v.at).map(|(k, _)| k.clone())
        {
            map.remove(&key);
        }
        map.insert(
            watch.key.clone(),
            Item {
                epoch,
                revision,
                head: watch.head.clone(),
                at,
                ticket: uuid::Uuid::new_v4().to_string(),
                summary,
            },
        );
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Query {
    mode: String,
    generation: String,
    run_id: String,
    task_id: String,
    repo_id: String,
    pr_number: i64,
    cursor: Option<Cursor>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    ticket: String,
    offset: usize,
}

#[derive(Clone, PartialEq, Eq)]
struct Link {
    key: String,
    head: String,
    checks: Option<String>,
    revision: i64,
    at: i64,
    due: Option<i64>,
    failures: u32,
    paused: bool,
    terminated: bool,
}

pub(super) fn oid(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

impl Query {
    fn link(&self, store: &OrchestrationStore, owner: &str) -> Result<Link> {
        if self.mode != "checks"
            || self.generation != store.generation()
            || !super::valid_repo(&self.repo_id)
            || !(1..=9_999_999_999).contains(&self.pr_number)
            || [&self.run_id, &self.task_id]
                .iter()
                .any(|v| v.is_empty() || v.len() > 128)
        {
            return Err(stale());
        }
        let key = format!("{}#{}", self.repo_id, self.pr_number);
        let row = store
            .conn
            .query_row(
                "SELECT w.head_oid,p.checks_hash,w.updated_at_ms,w.last_checked_ms,p.due_ms,
                 w.consecutive_read_failures,w.paused,w.terminated
             FROM pr_watches w JOIN runs r ON r.id=w.run_id AND r.coordinator_principal=?1
               AND r.state IN ('active','settled') AND r.pinned_repo_root IS NOT NULL
             JOIN tasks t ON t.id=w.task_id AND t.run_id=r.id AND t.parent_task_id IS NULL
             LEFT JOIN pr_poll_state p ON p.pr_key=w.pr_key
             WHERE w.host='github.com' AND w.pr_key=?2 AND w.repo_id=?3 AND w.pr_number=?4
               AND w.run_id=?5 AND w.task_id=?6",
                params![
                    owner,
                    key,
                    self.repo_id,
                    self.pr_number,
                    self.run_id,
                    self.task_id
                ],
                |r| {
                    Ok(Link {
                        key: key.clone(),
                        head: r.get(0)?,
                        checks: r.get(1)?,
                        revision: r.get(2)?,
                        at: r.get(3)?,
                        due: r.get(4)?,
                        failures: r.get(5)?,
                        paused: r.get(6)?,
                        terminated: r.get(7)?,
                    })
                },
            )
            .map_err(|_| stale())?;
        if !oid(&row.head) || row.revision < 1 || row.at < 1 || row.failures > 8 {
            return Err(stale());
        }
        Ok(row)
    }

    fn page(&self, link: &Link, report: Option<&Item>, epoch: u64, now: i64) -> Result<Value> {
        let expires = link.due.unwrap_or(0).min(link.at.saturating_add(MAX_AGE));
        let live = report.filter(|item| {
            item.epoch == epoch
                && item.revision == link.revision
                && item.at == link.at
                && item.head == link.head
                && link.checks.as_ref() == Some(&item.summary.hash)
                && link.at <= now
                && now < expires
        });
        let status = if link.terminated {
            "terminated"
        } else if link.paused {
            "paused"
        } else if link.failures > 0 {
            "failed"
        } else if live.is_some() {
            "observed"
        } else {
            "waiting"
        };
        let mut page = json!({"status":status,"generation":self.generation,"repoId":self.repo_id,
            "prNumber":self.pr_number,"runId":self.run_id,"taskId":self.task_id,"head":link.head,
            "failures":link.failures,"nextPollAtMs":link.due});
        if status != "observed" {
            if self.cursor.is_some() {
                return Err(stale());
            }
            return Ok(page);
        }
        let item = live.ok_or_else(stale)?;
        let offset = self.cursor.as_ref().map_or(0, |c| c.offset);
        let rows = &item.summary.checks;
        if let Some(c) = &self.cursor
            && (c.ticket != item.ticket
                || offset == 0
                || offset % PAGE != 0
                || offset >= rows.len())
        {
            return Err(stale());
        }
        let end = (offset + PAGE).min(rows.len());
        page["report"] = json!({"observedAtMs":link.at,"expiresAtMs":expires,"ticket":item.ticket,
            "offset":offset,"total":rows.len(),"checks":&rows[offset..end],
            "excluded":item.summary.excluded,"totals":item.summary.totals,"reviews":item.summary.reviews,
            "issueComments":item.summary.issue,"inlineComments":item.summary.inline,
            "next":(end<rows.len()).then_some(end)});
        Ok(page)
    }
}

pub(in crate::orchestration) fn execute(
    owner: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
) -> Result<(u64, Value)> {
    require_owner(owner, actor, req)?;
    let query: Query = serde_json::from_value(req.params.clone()).map_err(|_| stale())?;
    let store = owner.store_guard()?;
    admission::authorize(&store, actor, req)?;
    let link = query.link(&store, &actor.subject)?;
    let _authority = owner.authority_guard(COMMAND, epoch)?;
    let now = now_ms();
    let mut reports = owner.pr_reports.0.lock().map_err(|_| stale())?;
    reports.retain(|_, item| item.epoch == epoch && now.saturating_sub(item.at) < MAX_AGE);
    let body = query.page(&link, reports.get(&link.key), epoch, now)?;
    Ok((store.watermark_seq().map_err(|_| stale())?, body))
}

fn require_owner(
    owner: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
) -> Result<()> {
    if req.command != COMMAND
        || actor.channel != "desktop:main"
        || !domain_auth::is_desktop_human(actor)
        || actor.subject != "desktop-human"
        || actor.audience != "taomni.orchestration.desktop"
        || actor.run_id.is_some()
        || actor.epoch.is_some()
        || !owner.is_primary_writer()
    {
        return Err(stale());
    }
    Ok(())
}
