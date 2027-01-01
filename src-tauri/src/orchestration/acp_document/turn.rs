//! Freshly reviewed public text may accompany each question on the original
//! offline transport. No earlier delivery grants access to another file.
use super::{
    MAX_PENDING, OrchestrationService, OrchestrationStore, Pin, Plan, Result, Reviews, Source,
    TTL_MS, denied, now_ms, source, stale,
};
use crate::orchestration::{directory_identity::directory_id, scheduler::ClaimedDispatch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod batch;
mod columns;
mod records;
mod table;
use batch::{ApprovalSet, Part};
mod transfer;
pub(in crate::orchestration) use transfer::{Delivery, Received};

const LIMIT: usize = 4096;
const COMMAND: &str = "orchestration_acp_background";
pub(in crate::orchestration) const SOURCE_TYPES: &[&str] =
    &["rs", "py", "ts", "tsx", "js", "go", "c", "h", "cpp"];
pub(in crate::orchestration) const PROSE_TYPES: &[&str] = &["txt", "md"];

pub(in crate::orchestration) const RECORD_TYPES: &[&str] = &["json"];
pub(in crate::orchestration) const TABLE_TYPES: &[&str] = &["csv"];

pub(in crate::orchestration) const JSONL_TYPES: &[&str] = &["jsonl"];
pub(in crate::orchestration) const NDJSON_TYPES: &[&str] = &["ndjson"];
pub(in crate::orchestration) const TSV_TYPES: &[&str] = &["tsv"];

mod formats;
use formats::Kind;

fn source_marker<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    if bool::deserialize(d)? {
        Ok(Some(true))
    } else {
        Err(serde::de::Error::custom("invalid source decision"))
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Known {
    turn: i64,
    release: String,
    bytes: usize,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "batch::count"
    )]
    files: Option<usize>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    sources: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    tables: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    quoted_tables: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    records: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    columns: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    objects: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    tsv: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    jsonl: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "source_marker"
    )]
    ndjson: Option<bool>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) enum Consent {
    Add {
        added: Known,
        digest: String,
        confirmed: bool,
    },
    Reuse {
        added: Known,
        confirmed: bool,
    },
    Extend {
        known: Prior,
        added: Known,
        digest: String,
        confirmed: bool,
    },
    Workspace {
        known: Prior<true>,
        added: Known,
        entries: batch::Approvals,
        confirmed: bool,
    },
    ReuseAll {
        known: Prior,
        confirmed: bool,
    },
}

mod series;
pub(in crate::orchestration) use series::Prior;

// Keep paths and metadata in revocable slots. No file text, window
// authorization, handle or secret lease token is retained here.
#[derive(Default)]
pub(super) struct Slots {
    entries: Mutex<BTreeMap<String, Record>>,
}

impl Slots {
    pub(super) fn revoke(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn remove(&self, key: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }
}

#[derive(Clone)]
struct Record {
    scope: Permit,
    parts: Vec<Part>,
    known: Known,
    queued: bool,
}

#[derive(Clone)]
pub(in crate::orchestration) struct Permit {
    plan: Plan,
    workspace: bool,
    root_id: String,
    process: Weak<AtomicBool>,
    dispatch: String,
    prior: String,
    lease: [u8; 32],
    vault: u64,
    next: i64,
    issued: i64,
    expires: i64,
    deadline: Instant,
}

fn lease(owner: &OrchestrationService, c: &ClaimedDispatch) -> Result<[u8; 32]> {
    let (user, id, _) = owner.leases.current_worker(
        owner.generation(),
        owner.instance_id(),
        &c.dispatch_id,
        u64::try_from(c.epoch).map_err(|_| denied())?,
        now_ms(),
    )?;
    if user.subject != format!("worker:{}", c.task_id)
        || user.run_id.as_deref() != Some(c.run_id.as_str())
    {
        return Err(denied());
    }
    Ok(id)
}

fn ordinary(value: &str) -> bool {
    let folded = Zeroizing::new(value.to_ascii_lowercase());
    !value.contains("AIza")
        && !["-----begin ", "sk-ant-", "sk-proj-", "ghp_", "github_pat_", "xoxb-", "bearer eyj"]
            .iter().any(|key| folded.contains(*key))
        && !folded.as_bytes().windows(38).any(|w|w.starts_with(b"lease-")&&w[6..].iter().all(u8::is_ascii_hexdigit))
        && !value.chars().any(|c| matches!(c,
            '\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}

impl Permit {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::orchestration) fn current(
        owner: &OrchestrationService,
        store: &OrchestrationStore,
        pin: &Pin,
        claim: &ClaimedDispatch,
        process: &Arc<AtomicBool>,
        prior: &str,
        expires: i64,
        vault: u64,
    ) -> Result<Self> {
        let plan = Plan::read(store, pin, &claim.run_id, &claim.task_id, false)?;
        if !owner.is_primary_writer()
            || owner.generation() != plan.generation
            || owner.vault_epoch() != vault
            || owner.is_vault_locked()
            || claim.attempt_seq != 1
            || claim.resumed != (claim.epoch > 1)
            || !(1..8).contains(&claim.epoch)
            || process.load(Ordering::Acquire)
        {
            return Err(stale());
        }
        source::validate_root(&plan.root, owner.data_dir().ok_or_else(denied)?)?;
        let root_id = directory_id(&plan.root).map_err(|_| denied())?;
        let now = now_ms();
        let expires = expires.min(now.checked_add(TTL_MS).ok_or_else(denied)?);
        if expires <= now {
            return Err(stale());
        }
        Ok(Self {
            plan,
            workspace: pin.workspace_snapshot(),
            root_id,
            process: Arc::downgrade(process),
            dispatch: claim.dispatch_id.clone(),
            prior: prior.to_owned(),
            lease: lease(owner, claim)?,
            issued: now,
            vault,
            next: claim.epoch + 1,
            expires,
            deadline: Instant::now() + Duration::from_millis((expires - now) as u64),
        })
    }

    pub(in crate::orchestration) fn root(&self) -> &Path {
        &self.plan.root
    }

    fn valid(&self, owner: &OrchestrationService) -> bool {
        (self.issued..self.expires).contains(&now_ms())
            && Instant::now() < self.deadline
            && owner.is_primary_writer()
            && owner.generation() == self.plan.generation
            && owner.vault_epoch() == self.vault
            && !owner.is_vault_locked()
            && self
                .process
                .upgrade()
                .is_some_and(|flag| !flag.load(Ordering::Acquire))
    }

    pub(in crate::orchestration) fn matches(
        &self,
        other: &Self,
        owner: &OrchestrationService,
    ) -> bool {
        self.valid(owner)
            && self.process.ptr_eq(&other.process)
            && self.plan == other.plan
            && self.workspace == other.workspace
            && self.root_id == other.root_id
            && self.dispatch == other.dispatch
            && self.lease == other.lease
            && self.prior == other.prior
            && self.vault == other.vault
            && self.next == other.next
    }

    pub(in crate::orchestration) fn capture(
        &self,
        owner: &OrchestrationService,
        path: &Path,
    ) -> Result<Preview> {
        let (source, text) = self.select(owner, path, PROSE_TYPES)?;
        let bytes = text.len();
        Ok(self.preview(vec![Part { source, bytes }], vec![text], bytes, Kind::Prose))
    }

    fn select(
        &self,
        owner: &OrchestrationService,
        path: &Path,
        extensions: &[&str],
    ) -> Result<(Source, Zeroizing<String>)> {
        if !self.valid(owner)
            || !path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| extensions.contains(&s))
        {
            return Err(denied());
        }
        let profile = owner.data_dir().ok_or_else(denied)?;
        let (file, text) =
            Source::capture_bounded(self.root(), profile, path, self.vault, LIMIT, extensions)?;
        if file.root_id != self.root_id
            || text.len() > LIMIT
            || !ordinary(&text)
            || !ordinary(&file.relative)
            || [self.root(), profile].iter().any(|p| {
                let Some(path) = p.to_str() else {
                    return true;
                };
                let known = path.replace('\\', "/").to_lowercase();
                let known = known.trim_start_matches("//?/");
                text.replace('\\', "/").to_lowercase().contains(known)
            })
            || !self.valid(owner)
        {
            return Err(denied());
        }
        Ok((file, text))
    }

    fn preview(
        &self,
        parts: Vec<Part>,
        texts: Vec<Zeroizing<String>>,
        bytes: usize,
        kind: Kind,
    ) -> Preview {
        let known = Known {
            turn: self.next,
            release: hex::encode(Sha256::digest(uuid::Uuid::new_v4().as_bytes())),
            bytes,
            files: (parts.len() > 1).then_some(parts.len()),
            sources: (kind == Kind::Sources).then_some(true),
            tables: (kind == Kind::Tables).then_some(true),
            quoted_tables: (kind == Kind::QuotedTables).then_some(true),
            records: (kind == Kind::Records).then_some(true),
            columns: (kind == Kind::Columns).then_some(true),
            objects: (kind == Kind::Objects).then_some(true),
            jsonl: (kind == Kind::Jsonl).then_some(true),
            ndjson: (kind == Kind::Ndjson).then_some(true),
            tsv: (kind == Kind::Tsv).then_some(true),
        };
        Preview {
            record: Record {
                scope: self.clone(),
                parts,
                known,
                queued: false,
            },
            texts,
        }
    }

    pub(in crate::orchestration) fn discard(
        &self,
        owner: &OrchestrationService,
        release: &str,
    ) -> Result<()> {
        let _guard = owner.authority_guard(COMMAND, self.vault)?;
        let mut slots = owner
            .acp_documents
            .turns
            .entries
            .lock()
            .map_err(|_| denied())?;
        if !slots
            .get(release)
            .is_some_and(|v| !v.queued && v.scope.matches(self, owner))
        {
            return Err(stale());
        }
        slots.remove(release);
        Ok(())
    }
}

pub(in crate::orchestration) struct Preview {
    record: Record,
    texts: Vec<Zeroizing<String>>,
}

impl Preview {
    pub(in crate::orchestration) fn publish(
        self,
        owner: &OrchestrationService,
        current: &Permit,
        revision: &str,
    ) -> Result<Value> {
        let record = self.record;
        let scope = &record.scope;
        if !scope.matches(current, owner) {
            return Err(stale());
        }
        if record.read(owner)? != self.texts {
            return Err(stale());
        }
        let mut response = json!({
            "status":"turnFileReady","generation":scope.plan.generation,"runId":scope.plan.run,
            "taskId":scope.plan.task,"peerRef":scope.plan.peer,"dispatchId":scope.dispatch,"revision":revision,
            "review":scope.prior,"added":record.known,"expiresAtMs":scope.expires
        });
        record.disclose(&mut response, &self.texts);
        let id = record.known.release.clone();
        let deadline = scope.deadline;
        let handle = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
        let _guard = owner.authority_guard(COMMAND, scope.vault)?;
        let mut slots = owner
            .acp_documents
            .turns
            .entries
            .lock()
            .map_err(|_| denied())?;
        slots.retain(|_, v| v.scope.valid(owner));
        if !scope.valid(owner)
            || slots
                .values()
                .any(|v| v.scope.dispatch == scope.dispatch && v.queued)
            || slots.contains_key(&id)
        {
            return Err(stale());
        }
        // A second native selection for this dispatch withdraws the old one.
        slots.retain(|_, v| v.scope.dispatch != scope.dispatch);
        if slots.len() >= MAX_PENDING {
            return Err(denied());
        }
        slots.insert(id.clone(), record);
        let reviews = Arc::downgrade(&owner.acp_documents);
        handle.spawn(async move {
            tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
            if let Some(r) = reviews.upgrade() {
                r.turns.remove(&id);
            }
        });
        Ok(response)
    }
}

// Reuse the original one-at-a-time system picker without extending the
// service lock, SQLite transaction or Vault guard across an OS dialog.
pub(in crate::orchestration) fn exclusive<T>(
    owner: &OrchestrationService,
    choose: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let picking = &owner.acp_documents.picking;
    if picking.swap(true, Ordering::AcqRel) {
        return Err(denied());
    }
    let _release = scopeguard::guard(picking, |flag| flag.store(false, Ordering::Release));
    choose()
}
