//! One manually tagged, locked-down ordinary Browser bookmark. This owner
//! endpoint cannot list the library, open a URL or mint an Agent receipt.
use super::{
    Arc, COMMAND, Connection, DUPLICATE, Database, Deserialize, Duration, Entry, GrantScope,
    Instant, Internal, Mutex, OrchestrationService, OrchestrationStore, Owner, Result, Serialize,
    Slot, TTL, Transaction, TransactionBehavior, Uuid, Value, authorize_domain_action, capture,
    denied, digest, json, now_ms, uuid,
};
mod library;
mod receipt;
mod shell;
use library::{Pair, Selected};
use receipt::{POLICY, Receipt};
use shell::Shell;
pub(crate) use shell::capture_request;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    public_copy: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    Inspect {
        selected: Selected,
        label: String,
    },
    ApproveSource {
        review: String,
        operation_id: String,
        binding: String,
        public_development: bool,
        acknowledge_history: bool,
    },
    Confirm {
        review: String,
        operation_id: String,
        binding: String,
        save_in_library: bool,
        no_connection: bool,
    },
    Dismiss {
        review: String,
        operation_id: String,
    },
    ReadBack {
        selected: Selected,
        label: String,
        receipt: Receipt,
    },
}

struct Client<'a> {
    ctx: Owner<'a>,
    shell: &'a Shell,
}

impl Client<'_> {
    fn live(&self) -> Result<()> {
        self.shell.valid()?;
        self.ctx.live()
    }
    fn publish<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        self.shell.valid()?;
        self.ctx.publish(|| self.shell.publish(action))
    }
}

#[derive(Default)]
pub(super) struct Pending(Mutex<Option<Plan>>);

impl Pending {
    pub(super) fn clear(&self, subscription: Option<&str>) {
        if let Ok(mut active) = self.0.lock()
            && active
                .as_ref()
                .is_some_and(|p| subscription.is_none_or(|id| p.subscription == id))
        {
            active.take();
        }
    }

    fn take(&self, client: &Client<'_>, review: &str) -> Result<Plan> {
        let mut active = self.0.lock().map_err(|_| denied())?;
        if !active
            .as_ref()
            .is_some_and(|p| p.review == review && p.subscription == client.ctx.subscription)
        {
            return Err(denied());
        }
        active.take().ok_or_else(denied)
    }
}

impl crate::orchestration::worker_sessions::Manager {
    pub(in crate::orchestration) fn unsubscribe_public_copy(&self, id: &str) {
        self.dev_profiles.copy.clear(Some(id))
    }
}

struct Plan {
    db: Database,
    pair: Pair,
    receipt: Receipt,
    review: String,
    source_approved: bool,
    started: Instant,
    subscription: String,
}

fn result(pair: &Pair, receipt: &Receipt, status: &str) -> Value {
    json!({"status":status,"receipt":receipt,"source":pair.view(),
        "entry":pair.target.view(),"opened":false,"overwroteExisting":false,
        "aiWriteDisabled":true,"workerGrant":false})
}

impl Plan {
    fn inspect(
        client: &Client<'_>,
        slot: &Slot,
        selected: Selected,
        label: String,
    ) -> Result<Value> {
        slot.clear();
        let pair = Pair::new(selected, label, client.ctx.vault)?;
        let db = Database::open(&client.ctx)?;
        let started = Instant::now();
        let receipt = Receipt::issue(&pair, &db, client)?;
        let operation = receipt.operation_id.clone();
        let reply = Self {
            pair,
            db,
            started,
            receipt,
            source_approved: false,
            review: Uuid::new_v4().to_string(),
            subscription: client.ctx.subscription.to_owned(),
        }
        .stage(client, slot)?;
        let weak = Arc::downgrade(client.ctx.service);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(TTL as u64).saturating_sub(started.elapsed()))
                .await;
            if let Some(service) = weak.upgrade()
                && let Ok(mut active) = service.worker_sessions.dev_profiles.copy.0.lock()
                && active
                    .as_ref()
                    .is_some_and(|p| p.receipt.operation_id == operation)
            {
                active.take();
            }
        });
        Ok(reply)
    }

    fn check_time(&self) -> Result<()> {
        if self.started.elapsed() >= Duration::from_millis(TTL as u64)
            || !(self.receipt.issued_at_ms..self.receipt.issued_at_ms + TTL).contains(&now_ms())
        {
            return Err(denied());
        }
        Ok(())
    }

    fn current(&self, client: &Client<'_>) -> Result<()> {
        self.check_time()?;
        self.db.current(&client.ctx)?;
        self.receipt.check(&self.pair, &self.db, client)
    }

    fn authorize(&self, client: &Client<'_>, store: &OrchestrationStore) -> Result<()> {
        self.current(client)?;
        let scope = GrantScope {
            actions: [DUPLICATE.into()].into_iter().collect(),
            permitted_labels: [Internal].into_iter().collect(),
            permitted_destinations: ["local:desktop".into()].into_iter().collect(),
            expires_at_ms: self.receipt.issued_at_ms + TTL,
            vault_epoch: client.ctx.vault,
            worktree_root: None,
        };
        authorize_domain_action(
            store,
            &scope,
            DUPLICATE,
            &[Internal],
            "local:desktop",
            None,
            client.ctx.vault,
            now_ms(),
        )
    }

    fn stage(self, client: &Client<'_>, slot: &Slot) -> Result<Value> {
        self.db.restart_budget()?;
        self.db.schema()?;
        self.current(client)?;
        self.pair.available(&self.db, &self.receipt)?;
        let phase = if self.source_approved {
            "copy"
        } else {
            "source"
        };
        let mut reply = result(&self.pair, &self.receipt, phase);
        reply["review"] = json!(self.review);
        reply["expiresAtMs"] = json!(self.receipt.issued_at_ms + TTL);
        client.publish(|| {
            self.check_time()?;
            self.db.current(&client.ctx)?;
            *slot.copy.0.lock().map_err(|_| denied())? = Some(self);
            Ok(reply)
        })
    }

    fn approved(&self, operation: &str, binding: &str, source_approved: bool) -> Result<()> {
        if self.receipt.operation_id != operation
            || self.receipt.binding != binding
            || self.source_approved != source_approved
        {
            return Err(denied());
        }
        Ok(())
    }

    fn commit(self, client: &Client<'_>) -> Result<Value> {
        client.live()?;
        self.db.restart_budget()?;
        self.current(client)?;
        let tx = Transaction::new_unchecked(&self.db.conn, TransactionBehavior::Immediate)
            .map_err(|_| denied())?;
        self.db.schema()?;
        let service = client.ctx.service;
        self.authorize(client, &*service.store_guard()?)?;
        self.pair.insert(&self.db, &self.receipt)?;
        // The journal and session library are separate databases. An
        // authorization without a matching row is never a successful copy.
        client.live()?;
        service.commit_admitted(COMMAND, client.ctx.vault, |store| {
            self.authorize(client, store)?;
            self.receipt.record(store)
        })?;
        let store = service.store_guard()?;
        self.authorize(client, &store)?;
        self.receipt.require(&store)?;
        self.pair.copied(&self.db, &self.receipt)?;
        client.publish(|| {
            self.check_time()?;
            self.db.current(&client.ctx)?;
            tx.commit().map_err(|_| denied())
        })?;
        self.current(client)?;
        self.pair.copied(&self.db, &self.receipt)?;
        self.receipt.require(&store)?;
        let mut reply = result(&self.pair, &self.receipt, "saved");
        reply["review"] = json!(self.review);
        self.db.current(&client.ctx)?;
        Ok(reply)
    }
}

// An explicit retry of *only* the read side. There is no fresh review,
// approval, mutation or replacement if either side is absent. A match
// describes the current bytes, not an assertion of continuous history.
fn read_back(
    client: &Client<'_>,
    selected: Selected,
    label: String,
    receipt: Receipt,
) -> Result<Value> {
    let pair = Pair::new(selected, label, client.ctx.vault)?;
    let db = Database::read_only(&client.ctx)?;
    receipt.check(&pair, &db, client)?;
    let store = client.ctx.service.store_guard()?;
    receipt.require(&store)?;
    pair.copied(&db, &receipt)?;
    db.current(&client.ctx)?;
    Ok(result(&pair, &receipt, "matched"))
}

impl Request {
    fn apply(
        self,
        service: &Arc<OrchestrationService>,
        vault: u64,
        main: &Connection,
        shell: &Shell,
    ) -> Result<Value> {
        if self.generation != service.generation()
            || self.subscription_id.is_empty()
            || self.subscription_id.len() > 128
        {
            return Err(denied());
        }
        let client = Client {
            ctx: Owner {
                service,
                main,
                vault,
                subscription: &self.subscription_id,
            },
            shell,
        };
        let slot = &service.worker_sessions.dev_profiles;
        let _busy = slot.busy.try_lock().map_err(|_| denied())?;
        client.live()?;
        let mut reply = match self.public_copy {
            Action::Inspect { selected, label } => Plan::inspect(&client, slot, selected, label)?,
            Action::ApproveSource {
                review,
                operation_id,
                binding,
                public_development,
                acknowledge_history,
            } => {
                let mut plan = slot.copy.take(&client, &review)?;
                plan.approved(&operation_id, &binding, false)?;
                if !public_development || !acknowledge_history {
                    return Err(denied());
                }
                plan.source_approved = true;
                plan.review = Uuid::new_v4().to_string();
                plan.stage(&client, slot)?
            }
            Action::Confirm {
                review,
                operation_id,
                binding,
                save_in_library,
                no_connection,
            } => {
                let plan = slot.copy.take(&client, &review)?;
                plan.approved(&operation_id, &binding, true)?;
                if !save_in_library || !no_connection {
                    return Err(denied());
                }
                plan.commit(&client)?
            }
            Action::Dismiss {
                review,
                operation_id,
            } => {
                let plan = slot.copy.take(&client, &review)?;
                if plan.receipt.operation_id != operation_id {
                    return Err(denied());
                }
                json!({"status":"dismissed","review":review,"operationId":operation_id})
            }
            Action::ReadBack {
                selected,
                label,
                receipt,
            } => read_back(&client, selected, label, receipt)?,
        };
        client.publish(|| {
            reply["generation"] = json!(self.generation);
            reply["subscriptionId"] = json!(self.subscription_id);
            Ok(reply)
        })
    }
}

#[cfg(test)]
pub(super) mod harness {
    use super::*;
    pub(in crate::orchestration::worker_sessions::dev_profiles) fn run(
        service: &Arc<OrchestrationService>,
        main: &Connection,
        raw: Value,
        epoch: u64,
        renderer: u64,
        current: u64,
        unlocked: bool,
    ) -> Result<Value> {
        let request: Request = serde_json::from_value(raw).map_err(|_| denied())?;
        request.apply(
            service,
            epoch,
            main,
            &Shell {
                generation: renderer,
                surface: shell::Surface::Test { current, unlocked },
            },
        )
    }

    pub(in crate::orchestration::worker_sessions::dev_profiles) fn expire(
        service: &OrchestrationService,
    ) {
        service
            .worker_sessions
            .dev_profiles
            .copy
            .0
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .started -= Duration::from_millis(TTL as u64 + 1);
    }

    pub(in crate::orchestration::worker_sessions::dev_profiles) fn origin(
        url: &str,
        dev: bool,
    ) -> bool {
        shell::local(&tauri::Url::parse(url).unwrap(), dev)
    }
}
