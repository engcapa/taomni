//! Owner-approved independent sessions. One review per current dispatch,
//! one exclusive connection per read, one delivery to the bound worker.
use super::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod access;
#[cfg(target_os = "linux")]
pub(crate) mod authentication;
mod bound_receipt;
mod catalog;
#[cfg(target_os = "linux")]
mod chat;
mod clickhouse;
#[cfg(target_os = "linux")]
mod companion;
#[cfg(unix)]
pub(crate) mod dev_profiles;
pub(in crate::orchestration) mod diagnosis;
mod engine;
mod foreign_key;
mod hbase;
mod hbase_flags;
#[cfg(target_os = "linux")]
mod header_discovery;
#[cfg(target_os = "linux")]
mod header_handoff;
#[cfg(target_os = "linux")]
mod header_navigation;
mod hive_columns;
#[cfg(target_os = "linux")]
mod hive_query;
#[cfg(target_os = "linux")]
mod hive_response;
#[cfg(target_os = "linux")]
mod hive_transaction;
mod indexes;
mod mariadb;
mod metadata;
#[cfg(target_os = "linux")]
mod mysql;
mod mysql_receipt;
mod notes;
mod oracle;
#[cfg(unix)]
mod owner_db;
mod panwei;
mod presto;
#[cfg(target_os = "linux")]
mod reader_http;
mod relation_stats;
#[cfg(target_os = "linux")]
mod selected_list;
mod selection_approval;
mod sqlserver;
mod starrocks;
mod trino;
#[cfg(target_os = "linux")]
mod verified_http;
#[cfg(target_os = "linux")]
mod verified_tls;
#[cfg(target_os = "linux")]
pub(crate) use notes::write as note_owner;
mod objects;
mod postgres;
mod receipt_api;
mod receipts;
mod redis;
mod resource;
mod route;
mod ssh;
#[cfg(target_os = "linux")]
mod text_handoff;
mod tunnel;
#[cfg(target_os = "linux")]
mod web;
pub(crate) mod workbook;
mod worker;
pub(in crate::orchestration) mod workspace;

use access::Access;
pub(super) use access::remember;
use catalog::Source;
use engine::{Engine, Scope};
use metadata::{Failure, Projection};
pub(crate) use receipt_api::{
    Request, execute, execute_chat, execute_notes, execute_remote, execute_storage, execute_web,
    execute_workspace,
};
pub(super) use receipts::recover;
use resource::Resource;
use route::Route;
pub(super) use worker::matches_request;

pub(crate) const WEB: &str = "orchestration_browser_session";
pub(super) const FOLLOW: &str = "browser.click";
pub(super) const SNAPSHOT: &str = "browser.snapshot";
pub(super) const WEB_HOST: &str = "browser:host:doc.rust-lang.org";
pub(crate) const LOCAL_CHAT: &str = "orchestration_local_chat";
pub(super) const CHAT: &str = "llm.chat";
pub(crate) const WORKBOOK: &str = "orchestration_workbook_session";
pub(super) const PUBLIC_PROFILE: &str = "session.read_public_profile";
pub(super) const PUBLIC_PROFILES: &str = "session.read_public_profiles";
pub(super) const PUBLIC_DIRECTORY: &str = "session.read_public_directory";
pub(super) const WORD_TABLE: &str = "viewer.read_public_docx_table";
pub(super) const ARCHIVE_MEMBERS: &str = "archive.list_public";
pub(super) const SELECTED_LIST: &str = "fs.list_selected";
pub(super) const INCLUDE_GRAPH: &str = "workspace.include_graph";
pub(super) const CELL_DIFFERENCES: &str = "viewer.compare_public_xlsx";
pub(super) const CELLS: &str = "viewer.read_public_xlsx";
pub(crate) const NOTES: &str = "orchestration_note_session";
pub(super) const NOTE_READ: &str = "notes.read";
pub(super) const NOTE_SEARCH: &str = "notes.search";
pub(crate) const STORAGE: &str = "orchestration_storage_session";
pub(super) const OBJECT_SIZE: &str = "storage.object_size";
pub(super) const OBJECT_LIST: &str = "storage.list_prefix";
pub(super) const OBJECT_FIELDS: &str = "storage.read_fields";
pub(super) const OBJECT_PATHS: &str = "storage.read_paths";
pub(super) const OBJECT_VERIFY: &str = "storage.verify_object";
pub(crate) const REMOTE: &str = "orchestration_remote_session";
pub(super) const TUNNEL_HEALTH: &str = "tunnel.read_health";
pub(super) const REVISION: &str = "terminal.run";
pub(super) const SSH_TREE: &str = "ssh.verify_tree";
pub(super) const SFTP_TEXT: &str = "sftp.read_public_text";
pub(super) const SFTP_RELEASE: &str = "sftp.read_release";
pub(super) const SFTP_VERIFY: &str = "sftp.verify_file";
pub(crate) const COMMAND: &str = "orchestration_database_session";
pub(super) const HBASE_GET: &str = "hbase.get";
pub(super) const HBASE_FLAGS: &str = "hbase.get_flags";
pub(super) const REDIS_KEYS: &str = "redis.list_keys";
pub(super) const REDIS_GET: &str = "redis.get";
pub(super) const REDIS_COUNTERS: &str = "redis.get_counters";
pub(super) const REDIS_HASH_FLAGS: &str = "redis.get_hash_flags";
pub(super) const REDIS_SET_MEMBERS: &str = "redis.check_set_members";
pub(super) const REDIS_PUBLIC_SCORES: &str = "redis.read_public_scores";
pub(super) fn restricted_action(name: &str) -> bool {
    Scope::from_action(name).is_some()
}
pub(super) const MYSQL_INDEXES: &str = "db.mysql.indexes";
pub(super) const MYSQL: &str = "db.mysql.describe";
pub(super) const MARIADB: &str = "db.mariadb.describe";
pub(super) const PANWEI: &str = "db.panweidb.describe";
pub(super) const CLICKHOUSE: &str = "db.clickhouse.describe";
pub(super) const STARROCKS: &str = "db.starrocks.describe";
pub(super) const TRINO: &str = "db.trino.describe";
pub(super) const PRESTO: &str = "db.presto.describe";
pub(super) const SQLSERVER: &str = "db.sqlserver.describe";
pub(super) const ORACLE: &str = "db.oracle.describe";
pub(super) const PG_FOREIGN_KEY: &str = "db.postgres.foreign_key";
pub(super) const PG_STATS: &str = "db.postgres.relation_stats";
pub(super) const PG_INDEXES: &str = "db.postgres.indexes";
pub(super) const ACTION: &str = "db.postgres.describe";
type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX_PARALLEL: usize = 16;

pub(super) fn single_plan(agent: &str, optional: &[String]) -> Result<bool> {
    let Some(engine) = optional.iter().find_map(|item| Scope::from_action(item)) else {
        return Ok(false);
    };
    if !cfg!(target_os = "linux")
        || optional != [engine.action()]
        || !super::delegate_authority::supports_agent(agent)
        || !configured(engine.action())
    {
        return Err(denied());
    }
    Ok(true)
}

pub(super) fn workspace_actions() -> Vec<&'static str> {
    [
        Scope::Build,
        Scope::ProjectBuild,
        Scope::ProjectTest,
        Scope::Test,
        Scope::Definition,
        Scope::References,
        Scope::Rename,
    ]
    .into_iter()
    .filter(|s| !workspace::recipes(*s).is_empty())
    .map(Scope::action)
    .collect()
}

pub(super) fn configured(action: &str) -> bool {
    let Some(scope) = Scope::from_action(action) else {
        return false;
    };
    if matches!(scope, Scope::Chat | Scope::Web | Scope::Link) {
        #[cfg(target_os = "linux")]
        return companion::configured();
        #[cfg(not(target_os = "linux"))]
        return false;
    }
    if scope.notes()
        || matches!(
            scope,
            Scope::Workbook
                | Scope::WorkbookDifferences
                | Scope::WordTable
                | Scope::ArchiveMembers
                | Scope::PublicProfile
                | Scope::SelectedList
                | Scope::IncludeGraph
                | Scope::PublicProfiles
                | Scope::PublicDirectory
        )
    {
        return cfg!(target_os = "linux");
    }
    if scope == Scope::Debug {
        return workspace::debug_available();
    }
    if scope.workspace() {
        return !workspace::recipes(scope).is_empty();
    }
    cfg!(target_os = "linux")
        && catalog::for_endpoint(scope.command())
            .is_ok_and(|rows| rows.iter().any(|v| v.scope() == scope))
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sessionBindingRequired",
    )
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.sessionReadUnavailable",
    )
}

#[derive(Default)]
pub(super) struct Manager {
    diagnosis: diagnosis::Recent,
    #[cfg(target_os = "linux")]
    note_owner: note_owner::Slot,
    #[cfg(unix)]
    dev_profiles: dev_profiles::Slot,
    #[cfg(unix)]
    pub(super) directory_limits: super::file_stat::limit::Manager,
    workbook: workbook::Slot,
    reviews: Mutex<HashMap<String, Arc<Review>>>,
    active: Mutex<HashMap<String, Arc<Operation>>>,
    #[cfg(all(test, target_os = "linux"))]
    observed_workspace_child: std::sync::atomic::AtomicU32,
}

struct Review {
    // The same revision observers are shared by the watcher, reader and
    // publisher. Never treat another one of these readers as a DB writer.
    gate: Mutex<()>,
    owner: Weak<OrchestrationService>,
    access: Access,
    resource: Resource,
    token: String,
    expires: i64,
}

impl Review {
    fn check(&self) -> Result<()> {
        let _reader = self.gate.lock().map_err(|_| denied())?;
        let owner = self.owner.upgrade().ok_or_else(denied)?;
        if self.access.scope != self.resource.scope() {
            return Err(denied());
        }
        self.resource.check()?;
        let s = owner.store_guard()?;
        self.verify(&owner, &s)
    }
}

struct Operation {
    mysql_witness: mysql_receipt::Witnesses,
    approval: Arc<Review>,
    id: String,
    expires: i64,
    stop: CancellationToken,
    data: Mutex<Option<Projection>>,
    #[cfg(target_os = "linux")]
    authentication: authentication::Slot,
    #[cfg(target_os = "linux")]
    text_recheck: std::sync::OnceLock<ssh::public_text::Authorization>,
    #[cfg(target_os = "linux")]
    navigation: header_navigation::Slot,
}

impl Manager {
    pub(super) fn revoke(&self) {
        #[cfg(target_os = "linux")]
        self.note_owner.clear();
        self.diagnosis.clear();
        self.workbook.revoke();
        #[cfg(unix)]
        self.dev_profiles.clear();
        #[cfg(unix)]
        self.directory_limits.revoke();
        if let Ok(mut reviews) = self.reviews.lock() {
            reviews.clear();
        }
        if let Ok(active) = self.active.lock() {
            for op in active.values() {
                op.cancel();
            }
        }
    }

    fn retain_review(&self, review: Arc<Review>) -> Result<()> {
        self.store_review(review, true)
    }

    fn store_review(&self, review: Arc<Review>, replace: bool) -> Result<()> {
        let now = now_ms();
        let mut reviews = self.reviews.lock().map_err(|_| denied())?;
        reviews.retain(|_, old| old.expires > now);
        if review.expires <= now
            || (!replace && reviews.contains_key(&review.access.dispatch))
            || (reviews.len() >= MAX_PARALLEL && !reviews.contains_key(&review.access.dispatch))
        {
            return Err(denied());
        }
        reviews.insert(review.access.dispatch.clone(), review);
        Ok(())
    }

    #[cfg(test)]
    fn take(&self, dispatch: &str, task: &str, token: &str, vault: u64) -> Result<Arc<Review>> {
        self.take_for(dispatch, task, token, vault, COMMAND)
    }

    fn take_for(
        &self,
        dispatch: &str,
        task: &str,
        token: &str,
        vault: u64,
        endpoint: &str,
    ) -> Result<Arc<Review>> {
        let mut reviews = self.reviews.lock().map_err(|_| denied())?;
        let review = reviews.get(dispatch).ok_or_else(denied)?;
        #[cfg(target_os = "linux")]
        if review.indexing() {
            return Err(denied());
        }
        if review.access.scope.worktree_selection()
            || review.access.scope.command() != endpoint
            || review.access.task != task
            || review.access.vault != vault
            || review.token != token
            || review.expires <= now_ms()
        {
            return Err(denied());
        }
        reviews.remove(dispatch).ok_or_else(denied)
    }

    fn reserve(&self, op: Arc<Operation>) -> Result<()> {
        let mut active = self.active.lock().map_err(|_| denied())?;
        let key = &op.approval.access.dispatch;
        if active.len() >= MAX_PARALLEL
            || active.contains_key(key)
            || (matches!(
                op.approval.access.scope,
                Scope::Chat
                    | Scope::Web
                    | Scope::Link
                    | Scope::Workbook
                    | Scope::WorkbookDifferences
                    | Scope::WordTable
                    | Scope::ArchiveMembers
                    | Scope::PublicProfile
                    | Scope::PublicProfiles
                    | Scope::PublicDirectory
            ) && active.values().any(|other| {
                other.approval.access.scope.command() == op.approval.access.scope.command()
            }))
            || (op.approval.access.scope.workspace()
                && active
                    .values()
                    .filter(|other| other.approval.access.scope.workspace())
                    .count()
                    >= 2)
        {
            return Err(denied());
        }
        active.insert(key.clone(), op);
        Ok(())
    }

    fn find(&self, dispatch: &str) -> Result<Option<Arc<Operation>>> {
        self.active
            .lock()
            .map_err(|_| denied())
            .map(|entries| entries.get(dispatch).cloned())
    }

    fn release(&self, op: &Operation) {
        if let Ok(mut active) = self.active.lock() {
            let key = &op.approval.access.dispatch;
            if active
                .get(key)
                .is_some_and(|v| std::ptr::eq(v.as_ref(), op))
            {
                active.remove(key);
            }
        }
    }
}

impl Operation {
    fn new(review: Arc<Review>) -> Result<Arc<Self>> {
        #[cfg(target_os = "linux")]
        if review.indexing() {
            return Err(denied());
        }
        let now = now_ms();
        let expires = review.access.deadline.min(now.saturating_add(90_000));
        let expires = if review.access.scope == Scope::TunnelHealth {
            expires.min(now.saturating_add(tunnel::TTL_MS))
        } else if matches!(
            review.access.scope,
            Scope::PublicProfile
                | Scope::PublicProfiles
                | Scope::PublicDirectory
                | Scope::SelectedList
                | Scope::IncludeGraph
        ) {
            expires.min(review.expires)
        } else if let Resource::Workbook(book) = &review.resource {
            expires.min(book.deadline())
        } else {
            expires
        };
        if review.expires <= now
            || expires <= now
            || matches!(&review.resource, Resource::Connection(remote) if remote.source.needs_reader)
        {
            return Err(denied());
        }
        Ok(Arc::new(Self {
            mysql_witness: mysql_receipt::Witnesses::new(review.access.scope, expires - now),
            approval: review,
            id: Uuid::new_v4().to_string(),
            expires,
            stop: CancellationToken::new(),
            data: Mutex::default(),
            #[cfg(target_os = "linux")]
            authentication: authentication::Slot::default(),
            #[cfg(target_os = "linux")]
            text_recheck: std::sync::OnceLock::new(),
            #[cfg(target_os = "linux")]
            navigation: header_navigation::Slot::default(),
        }))
    }

    fn start(self: &Arc<Self>, owner: &OrchestrationService) -> Result<()> {
        let review = &self.approval;
        review
            .while_current(|| {
                owner.commit_admitted(review.access.scope.command(), review.access.vault, |s| {
                    review.verify(owner, s)?;
                    #[cfg(target_os = "linux")]
                    if let Resource::PublicProfile(input) = &review.resource {
                        // A local refresh must not replace the original
                        // owner before reservation has actually committed.
                        return owner.with_owner_subscription(input.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    if let Resource::Workbook(input) = &review.resource {
                        return owner.with_owner_subscription(input.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    #[cfg(target_os = "linux")]
                    if review.access.scope.worktree_selection() {
                        let input = review.selected()?;
                        return owner.with_owner_subscription(input.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    #[cfg(target_os = "linux")]
                    if review.access.scope == Scope::Debug {
                        let plan = review.debug_sample()?;
                        return owner.with_owner_subscription(plan.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    if review.access.scope == Scope::TunnelHealth {
                        let grant = review.tunnel()?;
                        return owner.with_owner_subscription(grant.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    if review.access.scope.bound_selection() {
                        let grant = review
                            .remote()
                            .map_err(|_| denied())?
                            .selection_grant
                            .as_ref()
                            .ok_or_else(denied)?;
                        // Establish the non-transferable operation under
                        // the same live owner that acknowledged the exact selection.
                        return owner.with_owner_subscription(grant.subscriber(), || {
                            self.open(s)?;
                            owner.worker_sessions.reserve(self.clone())
                        });
                    }
                    self.open(s)?;
                    owner.worker_sessions.reserve(self.clone())
                })
            })
            .inspect_err(|_| owner.worker_sessions.release(self))
    }

    fn cancel(&self) {
        self.stop.cancel();
        if let Ok(mut data) = self.data.lock() {
            data.take();
        }
    }

    fn ensure_current(&self) -> Result<()> {
        if self.stop.is_cancelled() || now_ms() >= self.expires {
            return Err(denied());
        }
        if self.approval.access.scope.mysql_wire() {
            return self.observe_mysql();
        }
        self.approval.check()?;
        let scope = self.approval.access.scope;
        if scope.bound_selection()
            || scope.remote_comparison()
            || scope.storage_inspection()
            || matches!(
                scope,
                Scope::TunnelHealth
                    | Scope::Debug
                    | Scope::PublicDirectory
                    | Scope::SelectedList
                    | Scope::IncludeGraph
            )
        {
            let owner = self.approval.owner.upgrade().ok_or_else(denied)?;
            let store = owner.store_guard()?;
            let data = self.data.lock().map_err(|_| denied())?;
            self.verify_observed_receipt(&store, data.as_ref())?;
        }
        Ok(())
    }

    fn publish(&self, projection: Projection) -> Result<()> {
        let review = &self.approval;
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        review.while_current(|| {
            owner.commit_admitted(review.access.scope.command(), review.access.vault, |s| {
                review.verify(&owner, s)?;
                self.verify_bound_receipt(s,false)?;
                let mut data = self.data.lock().map_err(|_| denied())?;
                if data.is_some() || self.stop.is_cancelled()
                    || (review.access.scope==Scope::SftpPublicText&&review.resource.trust().is_none()) {
                    return Err(denied());
                }
                #[cfg(target_os="linux")]
                if let Projection::Chat(answer)=&projection
                    && answer.review!=review.token
                {
                    return Err(denied());
                }
                #[cfg(target_os="linux")]
                if let Projection::Web(snapshot)=&projection && snapshot.review!=review.token {return Err(denied());}
                #[cfg(target_os="linux")]
                if review.access.scope.worktree_selection() {
                    return self.publish_selected(&owner, s, &mut data, projection);
                }
                #[cfg(target_os="linux")]
                if review.access.scope==Scope::Debug {
                    review.debug_bound(&self.id,&projection)?;
                }
                if review.access.scope==Scope::TunnelHealth &&
                    !matches!(&projection, Projection::Health(value) if value.belongs_to(self)) {
                    return Err(denied());
                }
                if let Projection::HbaseFlag(value)=&projection && !value.belongs_to(review) {
                    return Err(denied());
                }
                if !relation_stats::bound(review,&projection) || !mariadb::bound(review,&projection)
                    || !panwei::bound(review,&projection)
                    || !clickhouse::bound(review,&projection)
                    || !starrocks::bound(review,&projection)
                    || !trino::bound(review,&projection)
                    || !presto::bound(review,&projection)
                    || !sqlserver::bound(review,&projection)
                    || !oracle::bound(review,&projection)
                    || !hbase_flags::bound(review,&projection)
                    || !redis::scores::bound(review,&projection)
                    || !objects::inspection::bound(review,&self.id,&projection)
                    || !objects::paths::bound(review,&projection)
                    || !ssh::comparison::bound(review,&self.id,&projection) {
                    return Err(denied());
                }
                if review.access.scope==Scope::PostgresForeignKey &&
                    !matches!(&projection,Projection::ForeignKey(value) if value.belongs_to(review)) {
                    return Err(denied());
                }
                if review.access.scope==Scope::RedisSetMembers &&
                    !matches!(&projection,Projection::SetMembers(values) if values.belongs_to(review)) {
                    return Err(denied());
                }
                if let Projection::HashFlags(values)=&projection && !values.belongs_to(review) {
                    return Err(denied());
                }
                if let Projection::Counters(values)=&projection && !values.belongs_to(review) {
                    return Err(denied());
                }
                #[cfg(target_os = "linux")]
                if let Projection::Release(value) = &projection && !value.belongs_to(review) {
                    return Err(denied());
                }
                if let Projection::ObjectFields(values)=&projection && !values.belongs_to(review) {
                    return Err(denied());
                }
                if review.resource.header_digest().is_some()||matches!(review.access.scope.command(),COMMAND|STORAGE|NOTES|LOCAL_CHAT|WEB|WORKBOOK){
                    review.resource.response(&self.id,&projection)?;
                }
                #[cfg(target_os = "linux")]
                self.authentication.check_delivery(self, s, false)?;
                if let Some(trust)=review.resource.trust(){
                    // Verify the exact projection before clearing any prior identity hold.
                    if review.access.scope==Scope::SftpPublicText {
                        #[cfg(target_os = "linux")]
                        self.public_text_current(s,&projection,false)?;
                        #[cfg(not(target_os = "linux"))]
                        return Err(denied());
                    }else {
                        review.resource.response(&self.id,&projection)?;
                    }
                    trust.success(s)?;
                }
                self.transition(s, "ready")?;
                let job = match &projection {
                    Projection::Process{recipe,exit} if !recipe.scope().language()=>Some((*recipe,*exit)),
                    #[cfg(target_os="linux")]
                    Projection::Language(answer) => {
                        review.resource.response(&self.id,&projection)?;
                        Some((answer.recipe,0))
                    }
                    _=>None,
                };
                if let Some((recipe,exit))=job{
                    if recipe.scope()!=review.access.scope{return Err(denied())}
                    let rows=s.conn.execute("UPDATE workspace_jobs SET exit_code=?1 WHERE operation_id=?2 AND recipe=?3 AND exit_code IS NULL",
                        rusqlite::params![i64::from(exit),self.id,recipe.id()]).map_err(|_|denied())?;
                    if rows!=1{return Err(denied())}
                }else if review.access.scope.workspace() && review.access.scope!=Scope::Debug{return Err(denied())}
                *data = Some(projection);
                Ok(())
            })
        })
    }

    fn finish(&self, state: &str) {
        let cancelled = self.stop.is_cancelled();
        self.cancel();
        if let Some(owner) = self.approval.owner.upgrade() {
            // A concurrent consumer may already have committed its final
            // receipt. The SQL guard never allows replacing that decision.
            let _ = self.finish_receipt(&owner, state, cancelled);
            owner.worker_sessions.release(self);
        }
    }

    async fn live(self: &Arc<Self>) -> bool {
        let op = self.clone();
        tokio::task::spawn_blocking(move || op.ensure_current().is_ok())
            .await
            .unwrap_or(false)
    }

    async fn read_live(self: &Arc<Self>) -> std::result::Result<Projection, Failure> {
        let read = engine::read(self.approval.clone(), self.stop.clone());
        tokio::pin!(read);
        loop {
            tokio::select! {
                result=&mut read=>break result,
                _=tokio::time::sleep(Duration::from_millis(200)), if !self.stop.is_cancelled()=>{
                    if !self.live().await{self.cancel();}
                }
            }
        }
    }

    async fn run(self: Arc<Self>) {
        let outcome = self.read_live().await;
        #[cfg(target_os = "linux")]
        let outcome = match outcome {
            Ok(first) if self.approval.access.scope == Scope::SftpPublicText => {
                self.second_read(first).await
            }
            other => other,
        };
        let state = match outcome {
            Err(Failure::Revoked)
                if matches!(
                    self.approval.access.scope,
                    Scope::SftpPublicText
                        | Scope::TunnelHealth
                        | Scope::SelectedList
                        | Scope::IncludeGraph
                ) && now_ms() >= self.expires =>
            {
                "expired"
            }
            Err(Failure::Cancelled)
                if self.approval.access.scope == Scope::TunnelHealth
                    && now_ms() >= self.expires =>
            {
                "expired"
            }
            Err(Failure::Cancelled) => "cancelled",
            Err(Failure::Unconfirmed) => "unconfirmed",
            Err(Failure::Revoked) => "revoked",
            Err(Failure::Failed) => "failed",
            Err(Failure::Permissions) => "permissions",
            Err(Failure::Route) => "route",
            Ok(projection) => {
                let op = self.clone();
                let published = tokio::task::spawn_blocking(move || op.publish(projection).is_ok())
                    .await
                    .unwrap_or(false);
                if published {
                    loop {
                        tokio::select! {
                            _=self.stop.cancelled()=>break,
                            _=tokio::time::sleep(Duration::from_millis(500))=>{
                                if !self.live().await{break;}
                            }
                        }
                    }
                }
                if now_ms() >= self.expires {
                    "expired"
                } else {
                    "revoked"
                }
            }
        };
        let _ = tokio::task::spawn_blocking(move || self.finish(state)).await;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
