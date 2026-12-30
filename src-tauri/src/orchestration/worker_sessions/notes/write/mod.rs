//! Linux main-owner mode of the existing Notes endpoint. No dispatch,
//! Worker credentials, project session, path argument or remote destination.
use super::{OrchestrationService, Result, denied, source};
use crate::orchestration::{
    command_authority::verify_live_mutation,
    domain_auth::authorize_domain_action,
    policy::{GrantScope, SensitivityLabel::Public},
    store::{OrchestrationStore, now_ms},
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;
mod database;
mod effect;
mod ledger;
#[cfg(test)]
mod tests;
mod versions;

use database::Database;
use ledger::Grant;

const COMMAND: &str = "notes.owner_write";
const TTL: i64 = 60_000;

fn digest(value: &impl Serialize) -> Result<String> {
    let bytes = Zeroizing::new(serde_json::to_vec(value).map_err(|_| denied())?);
    Ok(hex::encode(Sha256::digest(bytes.as_slice())))
}

fn uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    owner: Command,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Version {
        version: versions::Command,
    },
    VersionHistory {
        version: versions::Command,
        reviewed: Option<versions::Projection>,
    },
    VersionTimeline {
        version: versions::Command,
        reviewed: Option<versions::Projection>,
        acknowledge_redo: Option<bool>,
    },
    History {
        after: Option<String>,
    },
    Draft {
        title: String,
        body: String,
    },
    ReviewArchive {
        created_by: String,
        confirmed: bool,
    },
    Apply {
        review: String,
        operation_id: String,
        created_by: String,
        confirmed: bool,
        acknowledge_public: bool,
    },
    Dismiss {
        review: String,
    },
}

pub(crate) fn capture(owner: &OrchestrationService, window: &str) -> Result<u64> {
    if window != "main" || !owner.is_primary_writer() || owner.is_read_only() {
        return Err(denied());
    }
    owner.capture_request_epoch(COMMAND)
}

struct Text {
    title: Zeroizing<String>,
    body: Zeroizing<String>,
}

enum Intent {
    Create(Text, String),
    Archive(Grant, String),
}

struct Plan {
    db: Database,
    epoch: u64,
    subscription: String,
    started: i64,
    until: Instant,
    review: String,
    operation: String,
    created_by: String,
    intent: Intent,
}

#[derive(Default)]
pub(crate) struct Slot {
    serial: Mutex<()>,
    pending: Mutex<Option<Plan>>,
    version: versions::Slot,
}
impl Slot {
    pub(crate) fn clear(&self) {
        self.version.clear();
        self.clear_original();
    }

    fn clear_original(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = None
        }
    }

    fn take(&self, subscription: &str, review: &str) -> Result<Plan> {
        let mut pending = self.pending.lock().map_err(|_| denied())?;
        if !pending
            .as_ref()
            .is_some_and(|p| p.review == review && p.subscription == subscription)
        {
            return Err(denied());
        }
        pending.take().ok_or_else(denied)
    }
}

struct Context<'a> {
    owner: &'a Arc<OrchestrationService>,
    epoch: u64,
    subscription: &'a str,
    editor: &'a Connection,
    docked: &'a dyn Fn() -> bool,
}

impl Context<'_> {
    fn live(&self) -> Result<()> {
        verify_live_mutation(self.owner, COMMAND, self.epoch)?;
        if self.owner.is_read_only() || !self.owner.is_primary_writer() {
            return Err(denied());
        }
        self.owner
            .with_owner_subscription(self.subscription, || Ok(()))
    }

    fn publish<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _gate = self.owner.authority_guard(COMMAND, self.epoch)?;
        self.owner.with_owner_subscription(self.subscription, f)
    }

    fn review(&self, db: Database, intent: Intent, text: Option<Text>) -> Result<Value> {
        let operation = Uuid::new_v4().to_string();
        let (created_by, note, original, kind, content) = match &intent {
            Intent::Create(draft, _) => (operation.clone(), None, None, "create", draft),
            Intent::Archive(record, id) => (
                record.operation.clone(),
                Some(id.clone()),
                Some(record.at),
                "archive",
                text.as_ref().ok_or_else(denied)?,
            ),
        };
        let token = Uuid::new_v4().to_string();
        let started = now_ms();
        let view = json!({
            "status":"review","kind":kind,"title":content.title.as_str(),"body":content.body.as_str(),
            "tag":"agent-public","review":token,"expiresAtMs":started+TTL,
            "operationId":operation,"createdBy":created_by,"noteId":note,"originalAtMs":original
        });
        db.current(self)?;
        let plan = Plan {
            db,
            epoch: self.epoch,
            subscription: self.subscription.into(),
            started,
            until: Instant::now() + Duration::from_millis(TTL as u64),
            review: token.clone(),
            operation,
            created_by,
            intent,
        };
        self.publish(|| {
            let mut current = self
                .owner
                .worker_sessions
                .note_owner
                .pending
                .lock()
                .map_err(|_| denied())?;
            *current = Some(plan);
            Ok(())
        })?;
        // No global token cache or recoverable plaintext draft. Replacing a
        // preview drops its SQLite observer. A late expiry cannot evict a new one.
        let weak = Arc::downgrade(self.owner);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(TTL as u64)).await;
            if let Some(owner) = weak.upgrade()
                && let Ok(mut slot) = owner.worker_sessions.note_owner.pending.lock()
                && slot.as_ref().is_some_and(|p| p.review == token)
            {
                *slot = None;
            }
        });
        Ok(view)
    }
}

fn permit(store: &OrchestrationStore, epoch: u64, started: i64) -> Result<()> {
    let grant = GrantScope {
        actions: ["notes.write".into()].into_iter().collect(),
        permitted_labels: [Public].into_iter().collect(),
        permitted_destinations: ["local:notes".into()].into_iter().collect(),
        worktree_root: None,
        expires_at_ms: started + TTL,
        vault_epoch: epoch,
    };
    authorize_domain_action(
        store,
        &grant,
        "notes.write",
        &[Public],
        "local:notes",
        None,
        epoch,
        now_ms(),
    )
}

impl Plan {
    fn current(&self, ctx: &Context<'_>) -> Result<()> {
        ctx.live()?;
        if self.epoch != ctx.epoch
            || self.subscription != ctx.subscription
            || Instant::now() >= self.until
            || !(self.started..self.started + TTL).contains(&now_ms())
        {
            return Err(denied());
        }
        self.db.current(ctx)
    }
    fn permit(&self, store: &OrchestrationStore) -> Result<()> {
        permit(store, self.epoch, self.started)
    }

    fn publish(self, ctx: &Context<'_>) -> Result<Value> {
        let create = matches!(&self.intent, Intent::Create(..));
        if !(ctx.docked)() {
            return Err(denied());
        }
        self.db.begin_check(ctx)?;
        self.current(ctx)?;
        let tx = Transaction::new_unchecked(&self.db.conn, TransactionBehavior::Immediate)
            .map_err(|_| denied())?;
        self.current(ctx)?;
        {
            let store = ctx.owner.store_guard()?;
            self.permit(&store)?;
        }
        let (grant, note) = effect::stage(ctx, &self)?;
        // The Agent records permission, not a claim that a separate SQLite
        // commit succeeded. If anything fails now this grant is not replayable.
        ctx.owner.commit_admitted(COMMAND, ctx.epoch, |store| {
            self.current(ctx)?;
            self.permit(store)?;
            grant.save(store)?;
            effect::verify(&self, store, &grant, &note)
        })?;
        if !(ctx.docked)() {
            return Err(denied());
        }
        {
            let store = ctx.owner.store_guard()?;
            self.current(ctx)?;
            self.permit(&store)?;
            effect::verify(&self, &store, &grant, &note)?;
            ctx.publish(|| {
                if Instant::now() >= self.until
                    || !(self.started..self.started + TTL).contains(&now_ms())
                {
                    return Err(denied());
                }
                self.db.current(ctx)?;
                tx.commit().map_err(|_| denied())
            })?;
            // The reply must match authoritative readback. After an
            // uncertain reply, history can verify the pair independently.
            self.db.current(ctx)?;
            effect::verify(&self, &store, &grant, &note)?;
        }
        Ok(json!({
            "status":if create{"created"}else{"archived"},"review":self.review,
            "operationId":self.operation,"createdBy":self.created_by,"noteId":note,
            "authorizedAtMs":grant.at,"contentsOverwritten":false,"deleted":false,
            "tag":"agent-public","localOnly":true
        }))
    }
}

impl Request {
    // The body update requires the main renderer to be the sole window
    // that can currently host a Notes editor. Preserve the original
    // creation and archive rules, which only exclude floating Notes.
    pub(crate) fn sole_editor(&self) -> bool {
        matches!(
            &self.owner,
            Command::Version { .. }
                | Command::VersionHistory { .. }
                | Command::VersionTimeline { .. }
        )
    }

    pub(crate) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        epoch: u64,
        editor: &Connection,
        docked: impl Fn() -> bool,
    ) -> Result<Value> {
        if self.generation != owner.generation()
            || self.subscription_id.is_empty()
            || self.subscription_id.len() > 128
        {
            return Err(denied());
        }
        let ctx = Context {
            owner,
            epoch,
            editor,
            docked: &docked,
            subscription: &self.subscription_id,
        };
        let slot = &owner.worker_sessions.note_owner;
        let _serial = slot.serial.try_lock().map_err(|_| denied())?;
        ctx.live()?;
        match &self.owner {
            Command::Version { version }
            | Command::VersionHistory { version, .. }
            | Command::VersionTimeline { version, .. }
                if version.starts() =>
            {
                slot.clear_original()
            }
            Command::History { .. } | Command::Draft { .. } | Command::ReviewArchive { .. } => {
                slot.version.clear()
            }
            _ => {}
        }
        let mut response = match self.owner {
            Command::Version { version } => {
                slot.version
                    .execute(&ctx, version, versions::Edition::Single, None, None)?
            }
            Command::VersionHistory { version, reviewed } => {
                slot.version
                    .execute(&ctx, version, versions::Edition::History, reviewed, None)?
            }
            Command::VersionTimeline {
                version,
                reviewed,
                acknowledge_redo,
            } => slot.version.execute(
                &ctx,
                version,
                versions::Edition::Timeline,
                reviewed,
                acknowledge_redo,
            )?,

            Command::History { after } => {
                slot.clear();
                ledger::history(&ctx, after.as_deref())?
            }
            Command::Draft { title, body } => {
                if !docked() {
                    return Err(denied());
                }
                slot.clear();
                let text = Text {
                    title: Zeroizing::new(title),
                    body: Zeroizing::new(body),
                };
                if !source::writable(&text.title, &text.body, epoch) {
                    return Err(denied());
                }
                let db = Database::open(&ctx)?;
                let tag = db.tag(&text.title)?;
                ctx.review(db, Intent::Create(text, tag), None)?
            }
            Command::ReviewArchive {
                created_by,
                confirmed,
            } => {
                slot.clear();
                if !confirmed || !docked() {
                    return Err(denied());
                }
                let db = Database::open(&ctx)?;
                let (grant, note) = effect::original(&ctx, &db, &created_by)?;
                let text = Text {
                    title: Zeroizing::new(note.title),
                    body: Zeroizing::new(note.body),
                };
                ctx.review(db, Intent::Archive(grant, note.id), Some(text))?
            }
            Command::Apply {
                review,
                operation_id,
                created_by,
                confirmed,
                acknowledge_public,
            } => {
                let plan = slot.take(&self.subscription_id, &review)?;
                if !confirmed
                    || !acknowledge_public
                    || plan.operation != operation_id
                    || plan.created_by != created_by
                {
                    return Err(denied());
                }
                plan.publish(&ctx)?
            }
            Command::Dismiss { review } => {
                slot.take(&self.subscription_id, &review)?;
                json!({"status":"dismissed","review":review})
            }
        };
        ctx.publish(|| {
            response["generation"] = json!(self.generation);
            response["subscriptionId"] = json!(self.subscription_id);
            Ok(response)
        })
    }
}
