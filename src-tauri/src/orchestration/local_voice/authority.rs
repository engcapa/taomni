//! Keep the same main renderer, subscription, selected offline manager,
//! original Vault epoch and installed module throughout the decision.
use super::*;
use crate::orchestration::{
    contract::AuthenticatedPrincipal,
    domain_auth::{authorize_domain_action, dispatch_has_public_code_egress},
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use std::path::Path;
use taomni_plugin_services::{CoreOperationPermit, OperationKind};

const ACTION: &str = "voice.transcribe";

pub(super) fn eligible(
    disabled: bool,
    mode: &str,
    active: &str,
    language: &str,
    model: &ModelSelection,
) -> bool {
    !disabled
        && mode == "local"
        && input::model_id(active)
        && model.model_id == active
        && model.language == language
        && matches!(
            language,
            "auto" | "zh" | "en" | "ja" | "ko" | "fr" | "de" | "es" | "it"
        )
        && model.models_root.is_absolute()
}

impl Client {
    fn original(&self) -> Result<(Weak<AsrManager>, ModelSelection)> {
        let ai = self.ai.try_read().map_err(|_| denied())?;
        let selected = ai.asr.selection();
        let settings = &ai.config.asr;
        if !eligible(
            ai.config.fully_disabled,
            &settings.mode,
            &settings.active,
            &settings.language,
            selected,
        ) {
            return Err(denied());
        }
        Ok((Arc::downgrade(&ai.asr), selected.clone()))
    }
    fn current(&self, t: &Ticket) -> Result<()> {
        verify_live_mutation(&self.owner, COMMAND, t.epoch)?;
        if !t.live()
            || self.renderer != t.renderer
            || !self.owner.is_primary_writer()
            || self.owner.is_read_only()
            || !crate::webview_recovery::renderer_is_current(&self.app, "main", Some(t.renderer))
        {
            return Err(denied());
        }
        let (current, selection) = self.original()?;
        if selection != t.selection || !Weak::ptr_eq(&current, &t.engine) {
            return Err(denied());
        }
        Ok(())
    }
}

fn allows(store: &OrchestrationStore, epoch: u64, expires: i64) -> Result<()> {
    let grant = GrantScope {
        actions: [ACTION.into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        worktree_root: None,
        vault_epoch: epoch,
        expires_at_ms: expires,
    };
    let now = now_ms();
    let person = AuthenticatedPrincipal::desktop_human("main", now);
    if dispatch_has_public_code_egress(store, &person, &grant)? {
        return Err(denied());
    }
    authorize_domain_action(
        store,
        &grant,
        ACTION,
        &[SensitivityLabel::Confidential],
        "local:desktop",
        None,
        epoch,
        now,
    )
}

// A domain event would cause the subscribing renderer to refresh, thereby
// revoking the very subscription this permission must remain bound to.
// Store only a private, non-replayable authorization and no file identifiers.
const POLICY: &str = "voice.owner.transcribe.v1";
fn audit() -> String {
    json!({"action":ACTION,"desktopOnly":true,"egress":"local_llm_only"}).to_string()
}

pub(super) fn check_audit(
    store: &OrchestrationStore,
    operation: &str,
    at: i64,
    expires: i64,
) -> Result<()> {
    let now = now_ms();
    if !uuid(operation)
        || at > now
        || now >= expires
        || at < expires.saturating_sub((TTL * 1000) as i64)
    {
        return Err(denied());
    }
    let current: bool = store
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2
         AND decision='authorized' AND result=?3 AND created_at=?4 THEN 1 END)=1
         FROM audit_log WHERE operation_id=?1",
            rusqlite::params![operation, POLICY, audit(), at],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !current {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn authorize(
    store: &OrchestrationStore,
    epoch: u64,
    expires: i64,
    operation: &str,
) -> Result<i64> {
    allows(store, epoch, expires)?;
    if store.conn.is_autocommit() || !uuid(operation) {
        return Err(denied());
    }
    let at = now_ms();
    let rows = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'desktop:main',?2,'authorized',?3,?4
         WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            rusqlite::params![operation, POLICY, audit(), at],
        )
        .map_err(|_| denied())?;
    if rows != 1 {
        return Err(denied());
    }
    check_audit(store, operation, at, expires)?;
    Ok(at)
}

impl Job {
    pub(super) fn begin(
        client: Arc<Client>,
        epoch: u64,
        subscription: String,
        context: String,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
        let owner = &client.owner;
        let registry = module(owner)?;
        let (engine, selection) = client.original()?;
        let ticket = Arc::new(Ticket {
            epoch,
            renderer: client.renderer,
            subscription,
            context,
            id: Uuid::new_v4().to_string(),
            operation: Uuid::new_v4().to_string(),
            authorized_at: OnceLock::new(),
            started: now_ms(),
            until: Instant::now() + Duration::from_secs(TTL),
            phase: AtomicU8::new(CHOOSING),
            cancel: CancellationToken::new(),
            registry: Arc::downgrade(&registry),
            engine,
            selection,
            selected: OnceLock::new(),
            text: Mutex::new(None),
        });
        {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            client.current(&ticket)?;
            owner.with_voice_subscription(&ticket.subscription, ticket.epoch, || {
                owner.local_voice.register(ticket.clone())
            })?;
        }
        // A chooser may outlive a window. Revoke pending or unrevealed
        // text after subscription loss, renderer recovery or ASR changes
        // even if that renderer never polls or sends Clear.
        let watcher = Self {
            client: client.clone(),
            ticket: ticket.clone(),
        };
        runtime.spawn(async move {
            loop {
                let t = &watcher.ticket;
                tokio::select! {
                    biased;
                    _=t.cancel.cancelled()=>return,
                    _=tokio::time::sleep_until(tokio::time::Instant::from_std(t.until))=>break,
                    _=tokio::time::sleep(Duration::from_millis(250))=>{}
                }
                if watcher.live().is_err() {
                    break;
                }
            }
            watcher.discard();
        });
        Ok(Self { client, ticket })
    }
    pub(super) fn profile(&self) -> Result<&Path> {
        self.client.owner.data_dir().ok_or_else(denied)
    }
    pub(super) fn registry(&self) -> Result<Arc<PluginRegistry>> {
        let registry = module(&self.client.owner)?;
        if !Weak::ptr_eq(&self.ticket.registry, &Arc::downgrade(&registry)) {
            return Err(denied());
        }
        Ok(registry)
    }
    fn admitted<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let owner = &self.client.owner;
        self.client.current(&self.ticket)?;
        owner.with_voice_subscription(&self.ticket.subscription, self.ticket.epoch, || {
            let current = owner.local_voice.active.lock().map_err(|_| denied())?;
            if !self.ticket.live()
                || !current
                    .item
                    .as_ref()
                    .is_some_and(|v| Arc::ptr_eq(v, &self.ticket))
            {
                return Err(denied());
            }
            f()
        })
    }
    pub(super) fn live(&self) -> Result<()> {
        self.admitted(|| Ok(()))
    }
    pub(super) fn permit(&self, deadline: Instant) -> Result<CoreOperationPermit> {
        self.live()?;
        self.registry()?
            .admit_core_operation(OperationKind::ReadData, deadline.min(self.ticket.until))
            .map_err(|_| denied())
    }

    pub(super) fn authorize(&self) -> Result<()> {
        let ticket = &self.ticket;
        let permit = self.permit(Instant::now() + Duration::from_secs(3))?;
        let at = self
            .client
            .owner
            .commit_admitted(COMMAND, ticket.epoch, |store| {
                self.live()?;
                permit.check_current().map_err(|_| denied())?;
                authorize(store, ticket.epoch, ticket.expires(), &ticket.operation)
            })?;
        ticket.authorized_at.set(at).map_err(|_| denied())?;
        self.policy()
    }

    pub(super) fn policy(&self) -> Result<()> {
        let store = self.client.owner.store_guard()?;
        let t = &self.ticket;
        allows(&store, t.epoch, t.expires())?;
        check_audit(
            &store,
            &t.operation,
            *t.authorized_at.get().ok_or_else(denied)?,
            t.expires(),
        )
    }

    // Keep this region free of payload reads, asynchronous dispatch and DB
    // access. A late result never crosses a changed owner or a new host.
    pub(super) fn publish<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.publish_for(&self.ticket.choice()?.plugin, f)
    }

    pub(super) fn publish_for<T>(
        &self,
        plugin: &agent_voice::Reader,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let permit = self.permit(Instant::now() + Duration::from_secs(3))?;
        let registry = self.registry()?;
        let owner = &self.client.owner;
        plugin
            .with_current(&registry, || {
                let _gate = owner.authority_guard(COMMAND, self.ticket.epoch)?;
                self.admitted(|| permit.with_current(f).map_err(|_| denied())?)
            })
            .map_err(|_| denied())?
    }
}
