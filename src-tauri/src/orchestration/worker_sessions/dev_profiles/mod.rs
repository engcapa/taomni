//! Personal development Browser profiles in the normal session library.
//! A saved configuration opens nothing. Workers never enumerate the
//! desktop library. Each public name requires a separate owner decision.
use super::{OrchestrationService, OrchestrationStore, Result, denied, now_ms};
use crate::orchestration::{
    command_authority::verify_live_mutation,
    domain_auth::authorize_domain_action,
    executor::EphemeralSecretFilter,
    policy::{GrantScope, SensitivityLabel::Internal},
    search_projection::restricted,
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

pub(crate) mod copy;
mod database;
#[cfg(target_os = "linux")]
pub(super) mod disclosure;
mod ledger;
#[cfg(test)]
mod tests;

use database::Database;
use ledger::Grant;

const COMMAND: &str = "orchestration_browser_session";
const TTL: i64 = 90_000;
const CREATE: &str = "session.create";
const DUPLICATE: &str = "session.duplicate";

fn digest(value: &impl Serialize) -> Result<String> {
    let data = Zeroizing::new(serde_json::to_vec(value).map_err(|_| denied())?);
    Ok(hex::encode(Sha256::digest(data.as_slice())))
}

fn uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == value)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    profile: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    #[cfg(target_os = "linux")]
    Share {
        request: disclosure::Request,
    },
    #[cfg(target_os = "linux")]
    ShareNames {
        request: disclosure::Request,
    },
    #[cfg(target_os = "linux")]
    ShareDirectory {
        request: disclosure::Request,
    },
    #[serde(rename = "session.list")]
    List {
        after: Option<String>,
    },
    #[serde(rename = "session.get")]
    Get {
        operation_id: String,
    },
    #[serde(rename = "session.create")]
    Create {
        label: String,
        port: u16,
    },
    #[serde(rename = "session.duplicate")]
    Duplicate {
        operation_id: String,
        source: String,
        label: String,
    },
    Confirm {
        review: String,
        operation_id: String,
        action: String,
        confirmed: bool,
        development_only: bool,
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

#[derive(PartialEq, Eq, Debug, Serialize)]
struct Entry {
    label: String,
    port: u16,
}

impl Entry {
    fn new(label: String, port: u16, vault: u64) -> Result<Self> {
        if port < 1024
            || label.is_empty()
            || label.len() > 96
            || label.chars().count() > 40
            || label.trim() != label
            || label.contains("  ")
            || label.chars().any(|c| {
                !(c.is_ascii_alphanumeric()
                    || matches!(c, ' ' | '-' | '_' | '\u{4e00}'..='\u{9fff}'))
            })
            || !label.chars().any(|c| c.is_alphanumeric())
            || restricted(&label, &EphemeralSecretFilter::new(vault, vec![]))
            || label.contains("AIza")
        {
            return Err(denied());
        }
        Ok(Self { label, port })
    }

    fn name(&self) -> String {
        format!("Dev · {}", self.label)
    }
    fn address(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    fn view(&self) -> Value {
        json!({"name":self.name(),"port":self.port,"address":self.address(),
            "protocol":"Browser","developmentOnly":true,"hasCredentials":false})
    }
}

struct Plan {
    db: Database,
    entry: Entry,
    source: Option<(Grant, Entry)>,
    vault: u64,
    subscription: String,
    operation: String,
    review: String,
    opened: i64,
    started: Instant,
}

#[derive(Default)]
pub(super) struct Slot {
    busy: Mutex<()>,
    review: Mutex<Option<Plan>>,
    copy: copy::Pending,
    #[cfg(target_os = "linux")]
    public_name: Mutex<Option<Arc<super::Review>>>,
}

impl Slot {
    pub(super) fn clear(&self) {
        self.copy.clear(None);
        #[cfg(target_os = "linux")]
        if let Ok(mut pending) = self.public_name.lock() {
            *pending = None;
        }
        if let Ok(mut pending) = self.review.lock() {
            *pending = None;
        }
    }

    fn take(&self, ctx: &Owner<'_>, review: &str) -> Result<Plan> {
        let mut guard = self.review.lock().map_err(|_| denied())?;
        if !guard
            .as_ref()
            .is_some_and(|p| p.review == review && p.subscription == ctx.subscription)
        {
            return Err(denied());
        }
        guard.take().ok_or_else(denied)
    }
}

struct Owner<'a> {
    service: &'a Arc<OrchestrationService>,
    main: &'a Connection,
    vault: u64,
    subscription: &'a str,
}

impl Owner<'_> {
    fn live(&self) -> Result<()> {
        if self.service.is_read_only() || !self.service.is_primary_writer() {
            return Err(denied());
        }
        verify_live_mutation(self.service, COMMAND, self.vault)?;
        self.service
            .with_owner_subscription(self.subscription, || Ok(()))
    }

    fn publish<T>(&self, deliver: impl FnOnce() -> Result<T>) -> Result<T> {
        let _authority = self.service.authority_guard(COMMAND, self.vault)?;
        self.service
            .with_owner_subscription(self.subscription, deliver)
    }

    fn review(&self, db: Database, entry: Entry, source: Option<(Grant, Entry)>) -> Result<Value> {
        db.available(&entry)?;
        let ticket = Uuid::new_v4().to_string();
        let plan = Plan {
            db,
            entry,
            source,
            subscription: self.subscription.to_owned(),
            vault: self.vault,
            operation: Uuid::new_v4().to_string(),
            review: ticket.clone(),
            started: Instant::now(),
            opened: now_ms(),
        };
        let reply = json!({"status":"review","action":plan.action(),"operationId":plan.operation,
            "review":plan.review,"expiresAtMs":plan.opened+TTL,"entry":plan.entry.view(),
            "original":plan.source.as_ref().map(|(grant,entry)|grant.detail(entry)).transpose()?});
        self.publish(|| {
            plan.db.current(self)?;
            let mut guard = self
                .service
                .worker_sessions
                .dev_profiles
                .review
                .lock()
                .map_err(|_| denied())?;
            *guard = Some(plan);
            Ok(())
        })?;
        let weak = Arc::downgrade(self.service);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(TTL as u64)).await;
            if let Some(owner) = weak.upgrade()
                && let Ok(mut active) = owner.worker_sessions.dev_profiles.review.lock()
                && active.as_ref().is_some_and(|p| p.review == ticket)
            {
                *active = None;
            }
        });
        Ok(reply)
    }
}

impl Plan {
    fn action(&self) -> &'static str {
        if self.source.is_some() {
            DUPLICATE
        } else {
            CREATE
        }
    }

    fn check(&self, ctx: &Owner<'_>) -> Result<()> {
        if self.vault != ctx.vault
            || self.subscription != ctx.subscription
            || self.started.elapsed().as_millis() >= TTL as u128
            || !(self.opened..self.opened + TTL).contains(&now_ms())
        {
            return Err(denied());
        }
        self.db.current(ctx)
    }

    fn authorize(&self, ctx: &Owner<'_>, store: &OrchestrationStore) -> Result<()> {
        self.check(ctx)?;
        if let Some((source, original)) = &self.source {
            source.require(store, &self.db.scope)?;
            if original != &self.db.exact(source, ctx.vault)? || original.port != self.entry.port {
                return Err(denied());
            }
        }
        let permission = GrantScope {
            actions: [self.action().into()].into_iter().collect(),
            permitted_labels: [Internal].into_iter().collect(),
            permitted_destinations: ["local:desktop".into()].into_iter().collect(),
            expires_at_ms: self.opened + TTL,
            vault_epoch: self.vault,
            worktree_root: None,
        };
        authorize_domain_action(
            store,
            &permission,
            self.action(),
            &[Internal],
            "local:desktop",
            None,
            ctx.vault,
            now_ms(),
        )
    }

    fn commit(self, ctx: &Owner<'_>) -> Result<Value> {
        ctx.live()?;
        self.db.restart_budget()?;
        self.check(ctx)?;
        let tx = Transaction::new_unchecked(&self.db.conn, TransactionBehavior::Immediate)
            .map_err(|_| denied())?;
        self.db.schema()?;
        self.authorize(ctx, &*ctx.service.store_guard()?)?;
        self.db.available(&self.entry)?;
        let grant = Grant::new(&self)?;
        self.db.insert(&grant, &self.entry)?;
        if self.db.exact(&grant, ctx.vault)? != self.entry {
            return Err(denied());
        }
        // Authorize this exact INSERT once. The audit alone does not prove
        // that the independent session database committed. Never replay it.
        ctx.service.commit_admitted(COMMAND, self.vault, |s| {
            self.authorize(ctx, s)?;
            grant.record(s)
        })?;
        let store = ctx.service.store_guard()?;
        self.authorize(ctx, &store)?;
        grant.require(&store, &self.db.scope)?;
        ctx.publish(|| {
            self.check(ctx)?;
            tx.commit().map_err(|_| denied())
        })?;
        let entry = self.db.exact(&grant, ctx.vault)?;
        self.check(ctx)?;
        Ok(
            json!({"status":"saved","review":self.review,"profile":grant.detail(&entry)?,
            "opened":false,"overwroteExisting":false}),
        )
    }
}

impl Request {
    pub(crate) fn apply(
        self,
        service: &Arc<OrchestrationService>,
        vault: u64,
        main: &Connection,
    ) -> Result<Value> {
        if self.generation != service.generation()
            || self.subscription_id.is_empty()
            || self.subscription_id.len() > 128
        {
            return Err(denied());
        }
        let ctx = Owner {
            service,
            vault,
            main,
            subscription: &self.subscription_id,
        };
        let slot = &service.worker_sessions.dev_profiles;
        let _busy = slot.busy.try_lock().map_err(|_| denied())?;
        ctx.live()?;
        let mut response = match self.profile {
            #[cfg(target_os = "linux")]
            Action::Share { request } => request.execute(&ctx, slot)?,
            #[cfg(target_os = "linux")]
            Action::ShareNames { request } => request.execute_names(&ctx, slot)?,
            #[cfg(target_os = "linux")]
            Action::ShareDirectory { request } => request.execute_directory(&ctx, slot)?,
            Action::Confirm {
                review,
                operation_id,
                action,
                confirmed,
                development_only,
            } => {
                let plan = slot.take(&ctx, &review)?;
                if !confirmed
                    || !development_only
                    || plan.operation != operation_id
                    || plan.action() != action
                {
                    return Err(denied());
                }
                plan.commit(&ctx)?
            }
            Action::Dismiss { review } => {
                slot.take(&ctx, &review)?;
                json!({"status":"dismissed","review":review})
            }
            action => {
                slot.clear();
                let db = Database::open(&ctx)?;
                match action {
                    Action::List { after } => ledger::page(&ctx, &db, after.as_deref())?,
                    Action::Get { operation_id } => {
                        let (grant, entry) = ledger::read(&ctx, &db, &operation_id)?;
                        json!({"status":"profile","profile":grant.detail(&entry)?})
                    }
                    Action::Create { label, port } => {
                        ctx.review(db, Entry::new(label, port, vault)?, None)?
                    }
                    Action::Duplicate {
                        operation_id,
                        source,
                        label,
                    } => {
                        let (grant, entry) = ledger::read(&ctx, &db, &operation_id)?;
                        if source != grant.binding()? {
                            return Err(denied());
                        }
                        let new = Entry::new(label, entry.port, vault)?;
                        ctx.review(db, new, Some((grant, entry)))?
                    }
                    _ => return Err(denied()),
                }
            }
        };
        ctx.publish(|| {
            response["generation"] = json!(self.generation);
            response["subscriptionId"] = json!(self.subscription_id);
            Ok(response)
        })
    }
}
