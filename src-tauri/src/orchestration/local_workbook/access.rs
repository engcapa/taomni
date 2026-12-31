//! A scoped, owner-only read. There is no worker, run, permission by
//! file type, background history or reusable claim on the chosen file.
use super::*;
use crate::orchestration::{
    contract::AuthenticatedPrincipal,
    domain_auth::{authorize_domain_action, dispatch_has_public_code_egress},
    policy::{GrantScope, SensitivityLabel},
    store::OrchestrationStore,
};
use taomni_plugin_services::{CoreOperationPermit, OperationKind};

pub(super) const ACTION: &str = "viewer.read_xlsx";
pub(super) const WORD: &str = "viewer.read_docx_table";
pub(super) const CSV: &str = "viewer.read_csv_range";
pub(super) const PAIR: &str = "fs.compare_file_metadata";

impl Format {
    fn action(self) -> &'static str {
        match self {
            Self::Workbook => ACTION,
            Self::WordTable => WORD,
            Self::Csv => CSV,
            Self::FilePair => PAIR,
        }
    }
    fn policy(self) -> &'static str {
        match self {
            Self::Workbook => "viewer.owner.workbook.v1",
            Self::WordTable => "viewer.owner.word_table.v1",
            Self::Csv => "viewer.owner.csv_range.v1",
            Self::FilePair => "fs.owner.file_pair.v1",
        }
    }
}

fn grant(store: &OrchestrationStore, t: &Ticket) -> Result<()> {
    if t.kind == Format::FilePair {
        t.approved_pair()?;
    } else {
        let d = t.decision.get().ok_or_else(denied)?;
        t.target(&d.id)?;
    }
    let principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let scope = GrantScope {
        actions: [t.kind.action().into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        worktree_root: None,
        expires_at_ms: t.expires(),
        vault_epoch: t.epoch,
    };
    if !t.live() || dispatch_has_public_code_egress(store, &principal, &scope)? {
        return Err(denied());
    }
    authorize_domain_action(
        store,
        &scope,
        t.kind.action(),
        &[SensitivityLabel::Confidential],
        "local:desktop",
        None,
        t.epoch,
        now_ms(),
    )
}

fn summary(t: &Ticket) -> String {
    json!({"action":t.kind.action(),"desktopOnly":true,"egress":"no_llm_body"}).to_string()
}

pub(super) fn audit(store: &OrchestrationStore, t: &Ticket, at: i64) -> Result<()> {
    grant(store, t)?;
    if !(t.started..t.expires()).contains(&at) || at > now_ms() {
        return Err(denied());
    }
    let exact: bool = store
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2
         AND decision='authorized' AND result=?3 AND created_at=?4 THEN 1 END)=1
         FROM audit_log WHERE operation_id=?1",
            rusqlite::params![t.operation, t.kind.policy(), summary(t), at],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !exact {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn save(store: &OrchestrationStore, t: &Ticket) -> Result<i64> {
    t.expect(READING)?;
    // grant() independently verifies the exact typed decision.
    if t.authorized.get().is_some() || store.conn.is_autocommit() {
        return Err(denied());
    }
    grant(store, t)?;
    let at = now_ms();
    let written = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'desktop:main',?2,'authorized',?3,?4 WHERE NOT EXISTS
         (SELECT 1 FROM audit_log WHERE operation_id=?1)",
            rusqlite::params![t.operation, t.kind.policy(), summary(t), at],
        )
        .map_err(|_| denied())?;
    if written != 1 {
        return Err(denied());
    }
    audit(store, t, at)?;
    Ok(at)
}

// A Core operation permit enforces the original Vault lease. No installed
// Office extension, signed host, endpoint or module permission is used.
pub(super) fn registry(owner: &OrchestrationService) -> Result<Arc<PluginRegistry>> {
    let registry = owner.live_plugin_registry().ok_or_else(denied)?;
    if !owner.is_primary_writer()
        || owner.is_read_only()
        || owner.is_vault_locked()
        || owner
            .data_dir()
            .ok_or_else(denied)?
            .canonicalize()
            .map_err(|_| denied())?
            != registry.data_profile().map_err(|_| denied())?.path()
    {
        return Err(denied());
    }
    Ok(registry)
}

impl Job {
    pub fn begin(
        client: Arc<Client>,
        epoch: u64,
        sub: String,
        context: String,
        kind: Format,
    ) -> Result<Self> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
        let owner = &client.owner;
        let original = registry(owner)?;
        let ticket = Arc::new(Ticket::new(
            client.renderer,
            sub,
            context,
            epoch,
            Arc::downgrade(&original),
            kind,
        ));
        {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            if !crate::webview_recovery::renderer_is_current(
                &client.app,
                "main",
                Some(ticket.renderer),
            ) {
                return Err(denied());
            }
            owner.with_owner_subscription(&ticket.subscription, || {
                owner.local_workbook.register(ticket.clone())
            })?;
        }
        let job = Self { client, ticket };
        let watcher = job.clone();
        handle.spawn(async move{
            loop {
                tokio::select! {
                    biased;
                    _=watcher.ticket.cancel.cancelled()=>return,
                    _=tokio::time::sleep_until(tokio::time::Instant::from_std(watcher.ticket.until))=>break,
                    _=tokio::time::sleep(Duration::from_millis(250))=>{}
                }
                if watcher.live().is_err(){break;}
            }
            watcher.discard();
        });
        Ok(job)
    }

    pub fn profile(&self) -> Result<&Path> {
        self.client.owner.data_dir().ok_or_else(denied)
    }

    fn admitted<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let owner = &self.client.owner;
        let t = &self.ticket;
        verify_live_mutation(owner, COMMAND, t.epoch)?;
        if !t.live()
            || t.renderer != self.client.renderer
            || !owner.is_primary_writer()
            || owner.is_read_only()
            || !crate::webview_recovery::renderer_is_current(
                &self.client.app,
                "main",
                Some(t.renderer),
            )
            || !owner
                .live_plugin_registry()
                .is_some_and(|r| Weak::ptr_eq(&Arc::downgrade(&r), &t.registry))
        {
            return Err(denied());
        }
        owner.with_owner_subscription(&t.subscription, || owner.local_workbook.pinned(t, f))
    }

    pub fn live(&self) -> Result<()> {
        self.admitted(|| Ok(()))
    }

    fn permit(&self) -> Result<CoreOperationPermit> {
        self.live()?;
        registry(&self.client.owner)?
            .admit_core_operation(
                OperationKind::ReadData,
                self.ticket
                    .until
                    .min(Instant::now() + Duration::from_secs(3)),
            )
            .map_err(|_| denied())
    }

    pub fn authorize(&self) -> Result<()> {
        let permit = self.permit()?;
        let t = &self.ticket;
        let at = self
            .client
            .owner
            .commit_admitted(COMMAND, t.epoch, |store| {
                self.live()?;
                permit.check_current().map_err(|_| denied())?;
                save(store, t)
            })?;
        t.authorized.set(at).map_err(|_| denied())?;
        self.policy()
    }
    pub fn policy(&self) -> Result<()> {
        let guard = self.client.owner.store_guard()?;
        audit(
            &guard,
            &self.ticket,
            *self.ticket.authorized.get().ok_or_else(denied)?,
        )
    }

    // No file or database IO while these short-lived guards are held.
    pub fn publish<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let permit = self.permit()?;
        let _gate = self
            .client
            .owner
            .authority_guard(COMMAND, self.ticket.epoch)?;
        self.admitted(|| permit.with_current(f).map_err(|_| denied())?)
    }
}
