//! Only categories chosen by the owner appear in the index. The original
//! Worker may select one row from any released page. No directory query
//! accepts a saved session ID, authorization ID, library path or address.
use super::*;
use std::collections::BTreeSet;

#[path = "directory_progress.rs"]
mod progress;

const PAGE: usize = 2;
const MAX_ITEMS: usize = 8;
const MAX_PAGES: usize = MAX_ITEMS.div_ceil(PAGE);
const VIEW: &str = "publicDevelopmentDirectory";
const PAGE_POLICY: &str = "worker.session.public-directory.page.v1";
const CAT: &str = "public-development-directory-v1";

#[derive(Copy, Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
enum Purpose {
    Frontend,
    Api,
    Docs,
    Admin,
    Preview,
    Testing,
    Monitoring,
    Sandbox,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::worker_sessions::dev_profiles::disclosure) struct Target {
    pub profile_operation_id: String,
    purpose: Purpose,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::worker_sessions::dev_profiles::disclosure) struct DirectoryChoice {
    profile_operation_id: String,
    purpose: Purpose,
    public_name_only: bool,
}

#[derive(Serialize)]
struct Item {
    purpose: Purpose,
    entry: String,
}

#[derive(Serialize, PartialEq, Eq)]
struct Stamp {
    at: i64,
    result: String,
}

pub(super) struct Directory {
    items: Vec<Item>,
    cursors: Vec<String>,
    pages: Mutex<Vec<Stamp>>,
    claimed: OnceLock<()>,
}

impl Directory {
    pub(super) fn new(grants: &[Grant], targets: &[Target]) -> Result<Self> {
        if !(2..=MAX_ITEMS).contains(&grants.len()) || grants.len() != targets.len() {
            return Err(denied());
        }
        let mut purposes = BTreeSet::new();
        let mut used = BTreeSet::new();
        for grant in grants {
            if !used.insert(grant.operation.clone()) || !used.insert(grant.session.clone()) {
                return Err(denied());
            }
        }
        let mut fresh = || {
            let key = Uuid::new_v4().to_string();
            used.insert(key.clone()).then_some(key).ok_or_else(denied)
        };
        let mut items = Vec::with_capacity(grants.len());
        let mut cursors = Vec::new();
        for (grant, target) in grants.iter().zip(targets) {
            if grant.operation != target.profile_operation_id || !purposes.insert(target.purpose) {
                return Err(denied());
            }
            if !items.is_empty() && items.len() % PAGE == 0 {
                cursors.push(fresh()?);
            }
            items.push(Item {
                purpose: target.purpose,
                entry: fresh()?,
            });
        }
        Ok(Self {
            items,
            cursors,
            pages: Mutex::default(),
            claimed: OnceLock::new(),
        })
    }

    pub(super) fn bind(&self, base: [u8; 32]) -> Result<[u8; 32]> {
        // The base is salted and includes each original approval, row,
        // current owner, lease window and dispatch. Rebind all opaque keys.
        let bytes = Zeroizing::new(
            serde_json::to_vec(&(CAT, base, &self.items, &self.cursors, PAGE))
                .map_err(|_| denied())?,
        );
        Ok(Sha256::digest(bytes.as_slice()).into())
    }

    pub(super) fn preview(&self, grants: &[Grant], names: Vec<String>) -> Result<Value> {
        if grants.len() != self.items.len() || grants.len() != names.len() {
            return Err(denied());
        }
        let rows = grants
            .iter()
            .zip(names)
            .zip(&self.items)
            .map(|((grant, name), item)| {
                let mut row = projection(name);
                row["profileOperationId"] = json!(grant.operation);
                row["purpose"] = json!(item.purpose);
                row
            })
            .collect();
        Ok(Value::Array(rows))
    }

    fn page_limit(&self) -> usize {
        self.items.len().div_ceil(PAGE)
    }

    pub(super) fn opened(&self, s: &OrchestrationStore, id: &str) -> Result<()> {
        progress::open(s, id, self.page_limit())
    }

    pub(super) fn verify_journal(
        &self,
        s: &OrchestrationStore,
        receipt: &Receipt,
        consumed: bool,
    ) -> Result<()> {
        let remembered = self.pages.lock().map_err(|_| denied())?;
        if consumed != self.claimed.get().is_some()
            || remembered.as_slice()
                != progress::verified(s, &receipt.operation, Some(self.page_limit()))?.as_slice()
        {
            return Err(denied());
        }
        Ok(())
    }

    fn page(
        &self,
        s: &OrchestrationStore,
        op: &Operation,
        receipt: &Receipt,
        params: &Value,
    ) -> Result<(u64, Value)> {
        let mut pages = self.pages.lock().map_err(|_| denied())?;
        let n = pages.len();
        let start = n * PAGE;
        let mut expected = json!({"action":"session.list","view":VIEW,"operationId":op.id});
        if n > 0 {
            expected["after"] = json!(self.cursors.get(n - 1).ok_or_else(denied)?);
        }
        if params != &expected || start >= self.items.len() {
            return Err(denied());
        }
        let end = (start + PAGE).min(self.items.len());
        let page = json!({"action":PUBLIC_DIRECTORY,"operationId":op.id,"view":VIEW,
            "after":expected["after"],"nextCursor":self.cursors.get(n),
            "items":&self.items[start..end]});
        let at = now_ms();
        if !(receipt.created..receipt.expires).contains(&at)
            || pages.last().is_some_and(|v| at < v.at)
        {
            return Err(denied());
        }
        // A successful page is an irreversible disclosure even when its reply
        // is lost. No category, cursor, entry handle or text goes to disk.
        let result = digest(&(
            PAGE_POLICY,
            &op.id,
            n,
            at,
            op.approval.resource.digest(),
            &page,
        ))?;
        let changed = s
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'worker:cli',?2,'released',?3,?4)",
                rusqlite::params![
                    format!("directory.page.{}.{n}", op.id),
                    PAGE_POLICY,
                    result,
                    at
                ],
            )
            .map_err(|_| denied())?;
        if changed != 1 {
            return Err(denied());
        }
        pages.push(Stamp { at, result });
        progress::advance(s, &op.id, self.page_limit(), &pages, false)?;
        drop(pages);
        // The operation remains ready. The owner polls the durable page
        // journal. A duplicate ready event could replace its subscription.
        let seq = s.watermark_seq().map_err(|_| denied())?;
        Ok((seq, page))
    }

    fn select(&self, id: &str, params: &Value) -> Result<usize> {
        let entry = params["entry"].as_str().ok_or_else(denied)?;
        let seen = self.pages.lock().map_err(|_| denied())?.len() * PAGE;
        let index = self
            .items
            .iter()
            .take(seen)
            .position(|item| item.entry == entry)
            .ok_or_else(denied)?;
        let item = &self.items[index];
        if params
            != &json!({"action":"session.get","operationId":id,"view":VIEW,
            "entry":item.entry,"purpose":item.purpose})
        {
            return Err(denied());
        }
        Ok(index)
    }
}

fn journal(s: &OrchestrationStore, id: &str, created: i64, expires: i64) -> Result<Vec<Stamp>> {
    if !uuid(id) {
        return Err(denied());
    }
    let prefix = format!("directory.page.{id}.");
    let mut query = s
        .conn
        .prepare(
            "SELECT operation_id,created_at,result,
           actor='worker:cli' AND decision='released' AND policy=?2
           AND length(CAST(result AS BLOB))=64 AND length(result)=64 AND result NOT GLOB '*[^a-f0-9]*'
           FROM audit_log WHERE operation_id GLOB ?1 ORDER BY operation_id LIMIT ?3",
        )
        .map_err(|_| denied())?;
    let mut rows = query
        .query(rusqlite::params![
            format!("{prefix}*"),
            PAGE_POLICY,
            i64::try_from(MAX_PAGES + 1).map_err(|_| denied())?
        ])
        .map_err(|_| denied())?;
    let mut pages = Vec::new();
    let mut last = created;
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let key: String = row.get(0).map_err(|_| denied())?;
        let at: i64 = row.get(1).map_err(|_| denied())?;
        let ok: bool = row.get(3).map_err(|_| denied())?;
        if !ok
            || pages.len() >= MAX_PAGES
            || key != format!("{prefix}{}", pages.len())
            || at < last
            || at >= expires
            || at > now_ms()
        {
            return Err(denied());
        }
        last = at;
        pages.push(Stamp {
            at,
            result: row.get(2).map_err(|_| denied())?,
        });
    }
    Ok(pages)
}

pub(in crate::orchestration::worker_sessions::dev_profiles::disclosure) fn add_progress(
    s: &OrchestrationStore,
    items: &mut [Value],
) -> Result<()> {
    for item in items {
        let operation = item["operationId"].as_str().ok_or_else(denied)?;
        // Even when historical metadata is inconsistent, an owner must
        // still be able to find and withdraw the operation.
        let count = progress::verified(s, operation, None)
            .ok()
            .map(|pages| pages.len());
        item["pagesReleased"] = json!(count);
    }
    Ok(())
}

impl Input {
    pub(in crate::orchestration::worker_sessions::dev_profiles::disclosure) fn approve_directory(
        &self,
        ctx: &Owner<'_>,
        approved: &[DirectoryChoice],
        preview_digest: &str,
    ) -> Result<()> {
        let directory = self.directory.as_ref().ok_or_else(denied)?;
        let access = &self.access;
        if access.scope != Scope::PublicDirectory
            || self.receipt.get().is_some()
            || self.grants.len() != approved.len()
            || self.grants.len() != directory.items.len()
        {
            return Err(denied());
        }
        let names = self.names()?;
        let mut rows = Vec::with_capacity(self.grants.len());
        for (((grant, item), choice), name) in self
            .grants
            .iter()
            .zip(&directory.items)
            .zip(approved)
            .zip(names)
        {
            if !choice.public_name_only
                || choice.purpose != item.purpose
                || choice.profile_operation_id != grant.operation
            {
                return Err(denied());
            }
            rows.push((&grant.operation, item.purpose, name, "Browser", true, false));
        }
        let visible = digest(&(
            CAT,
            &access.generation,
            &self.subscription,
            &access.run,
            &access.task,
            &access.dispatch,
            &access.agent,
            &self.context,
            &self.ticket,
            self.expires,
            PAGE,
            1,
            rows,
        ))?;
        if visible != preview_digest {
            return Err(denied());
        }
        self.check()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        ctx.live()
    }

    pub(in crate::orchestration::worker_sessions) fn deliver_directory(
        &self,
        s: &OrchestrationStore,
        op: &Operation,
        output: &Projection,
        params: &Value,
    ) -> Result<(u64, Value)> {
        let directory = self.directory.as_ref().ok_or_else(denied)?;
        let receipt = self.receipt.get().ok_or_else(denied)?;
        if s.conn.is_autocommit()
            || self.access.scope != Scope::PublicDirectory
            || op.stop.is_cancelled()
            || op.approval.token != self.ticket
            || op.id != receipt.operation
            || op.expires != receipt.expires
            || !matches!(output,Projection::PublicDirectory(v) if v==&self.proof)
        {
            return Err(denied());
        }
        self.live()?;
        directory.verify_journal(s, receipt, false)?;
        if params["action"] == "session.list" {
            return directory.page(s, op, receipt, params);
        }
        let index = directory.select(&op.id, params)?;
        let item = &directory.items[index];
        let name = self.names()?.into_iter().nth(index).ok_or_else(denied)?;
        let answer = json!({"action":PUBLIC_DIRECTORY,"operationId":op.id,"view":VIEW,
            "entry":item.entry,"purpose":item.purpose,"profile":projection(name)});
        // As with a released page, a failed final write must never allow a
        // second attempt to claim with the same in-memory authority.
        directory.claimed.set(()).map_err(|_| denied())?;
        let seq = op.transition(s, "consumed")?;
        let pages = directory.pages.lock().map_err(|_| denied())?;
        progress::advance(s, &op.id, directory.page_limit(), &pages, true)?;
        Ok((seq, answer))
    }
}
