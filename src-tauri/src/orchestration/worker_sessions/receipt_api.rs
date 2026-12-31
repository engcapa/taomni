use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: Option<String>,
    command: Command,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    #[cfg(target_os = "linux")]
    Tunnel {
        action: tunnel::Command,
    },
    History {},
    List {},
    #[cfg(target_os = "linux")]
    FollowDocument {
        from_page_id: String,
        page_id: String,
        route: crate::orchestration::https_route::Choice,
    },
    #[cfg(target_os = "linux")]
    OpenDocument {
        page_id: String,
        route: crate::orchestration::https_route::Choice,
    },
    #[cfg(target_os = "linux")]
    AskPublic {
        model_id: String,
        prompt: String,
    },
    SelectNotes {
        query: String,
    },
    #[cfg(target_os = "linux")]
    SelectedList {
        selection: selected_list::Request,
    },
    #[cfg(target_os = "linux")]
    PublicHeader {
        pair: header_handoff::Request,
    },
    #[cfg(target_os = "linux")]
    PublicRename {
        preview_only: bool,
        preview: header_handoff::SetRequest,
    },
    #[cfg(target_os = "linux")]
    HeaderDiscovery {
        discovery: header_discovery::Request,
    },
    #[cfg(target_os = "linux")]
    HeaderNavigation {
        navigation: header_navigation::Request,
    },
    #[cfg(target_os = "linux")]
    DebugSample {
        sample: workspace::debug::Request,
    },
    #[cfg(target_os = "linux")]
    PublicHeaders {
        set: header_handoff::SetRequest,
    },
    Inspect {
        recipe: workspace::Recipe,
        relative_path: String,
        project_files: Option<Vec<String>>,
        query: Option<workspace::Query>,
    },
    #[cfg(target_os = "linux")]
    BindOracleReader {
        decision: oracle::Binding,
    },
    #[cfg(target_os = "linux")]
    BindHbaseFlagsReader {
        decision: hbase_flags::Binding,
    },
    #[cfg(target_os = "linux")]
    BindHbaseReader {
        review: String,
        target_ref: String,
        #[serde(deserialize_with = "secret")]
        token: zeroize::Zeroizing<String>,
        confirmed: bool,
    },
    #[cfg(target_os = "linux")]
    PreviewPublicText {
        operation_id: String,
    },
    #[cfg(target_os = "linux")]
    AuthorizePublicText {
        operation_id: String,
        consent: text_handoff::Consent,
    },
    Review {
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        hash_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        set_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        foreign_key_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        stats_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        mariadb_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        panwei_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        clickhouse_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        starrocks_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        trino_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        presto_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        sqlserver_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        oracle_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        flags_owner: Option<String>,
        #[serde(default, deserialize_with = "selection_approval::subscriber")]
        paths_owner: Option<String>,
        target_ref: String,
        route: route::Choice,
    },
    Start {
        review: String,
        confirmed: bool,
        acknowledge_host_change: Option<bool>,
        acknowledge_public_notes: Option<bool>,
        acknowledge_public_chat: Option<bool>,
        acknowledge_public_document: Option<bool>,
        acknowledge_public_link: Option<bool>,
        #[serde(default, deserialize_with = "release_consent")]
        acknowledge_public_release: Option<ReleaseConsent>,
        #[serde(default, deserialize_with = "release_consent")]
        acknowledge_public_text: Option<ReleaseConsent>,
        #[serde(default, deserialize_with = "redis::hash_approval::consent")]
        acknowledge_public_hash: Option<redis::hash_approval::Consent>,
        #[serde(default, deserialize_with = "redis::set_approval::consent")]
        acknowledge_public_set: Option<redis::set_approval::Consent>,
        #[serde(default, deserialize_with = "foreign_key::consent")]
        acknowledge_foreign_key: Option<foreign_key::Consent>,
        #[serde(default, deserialize_with = "relation_stats::consent")]
        acknowledge_relation_stats: Option<relation_stats::Consent>,
        #[serde(default, deserialize_with = "mariadb::consent")]
        acknowledge_mariadb: Option<mariadb::Consent>,
        #[serde(default, deserialize_with = "panwei::consent")]
        acknowledge_panwei: Option<panwei::Consent>,
        #[serde(default, deserialize_with = "clickhouse::consent")]
        acknowledge_clickhouse: Option<clickhouse::Consent>,
        #[serde(default, deserialize_with = "starrocks::consent")]
        acknowledge_starrocks: Option<starrocks::Consent>,
        #[serde(default, deserialize_with = "trino::consent")]
        acknowledge_trino: Option<trino::Consent>,
        #[serde(default, deserialize_with = "presto::consent")]
        acknowledge_presto: Option<presto::Consent>,
        #[serde(default, deserialize_with = "sqlserver::consent")]
        acknowledge_sqlserver: Option<sqlserver::Consent>,
        #[serde(default, deserialize_with = "oracle::consent")]
        acknowledge_oracle: Option<oracle::Consent>,
        #[serde(default, deserialize_with = "hbase_flags::consent")]
        acknowledge_flags: Option<hbase_flags::Consent>,
        #[serde(default, deserialize_with = "objects::paths::consent")]
        acknowledge_paths: Option<objects::paths::Consent>,
        project_digest: Option<String>,
    },
    Cancel {
        operation_id: String,
    },
    Dismiss {
        review: String,
    },
}

#[cfg(target_os = "linux")]
fn secret<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<zeroize::Zeroizing<String>, D::Error> {
    String::deserialize(input).map(zeroize::Zeroizing::new)
}

impl Request {
    #[cfg(test)]
    pub(super) fn apply(self, owner: &Arc<OrchestrationService>, vault: u64) -> Result<Value> {
        self.apply_for(owner, vault, COMMAND)
    }
    pub(super) fn workbook_control(
        generation: String,
        task_id: String,
        dispatch_id: Option<String>,
        cancel: Option<String>,
    ) -> Self {
        let command = match cancel {
            Some(operation_id) => Command::Cancel { operation_id },
            None => Command::History {},
        };
        Self {
            generation,
            task_id,
            dispatch_id,
            command,
        }
    }

    pub(super) fn apply_for(
        self,
        owner: &Arc<OrchestrationService>,
        vault: u64,
        endpoint: &'static str,
    ) -> Result<Value> {
        if self.generation != owner.generation()
            || !owner.is_primary_writer()
            || self.task_id.is_empty()
            || self.task_id.len() > 128
        {
            return Err(denied());
        }
        let dispatch = self.dispatch_id.as_deref().unwrap_or_default();
        let task = &self.task_id;
        let manager = &owner.worker_sessions;
        let access = || {
            let store = owner.store_guard()?;
            let access = Access::load(owner, &store, task, dispatch, vault)?;
            if access.scope.command() != endpoint {
                return Err(denied());
            }
            Ok(access)
        };
        let take = |token: &str| -> Result<Arc<Review>> {
            let value = manager.take_for(dispatch, task, token, vault, endpoint)?;
            Ok(value)
        };
        let publish = |access: Access, resource: Resource, exclusive: bool| -> Result<Value> {
            let expires = access.deadline.min(now_ms().saturating_add(60_000));
            #[cfg(target_os = "linux")]
            let expires = match &resource {
                Resource::Workspace(input) => {
                    input.discovery_deadline().unwrap_or(expires).min(expires)
                }
                _ => expires,
            };
            let pending = Arc::new(Review {
                gate: Mutex::new(()),
                owner: Arc::downgrade(owner),
                resource,
                access,
                expires,
                token: Uuid::new_v4().to_string(),
            });
            pending.check()?;
            let view = pending.preview();
            let _guard = owner.authority_guard(endpoint, vault)?;
            if exclusive {
                manager.store_review(pending.clone(), false)?;
            } else {
                manager.retain_review(pending.clone())?;
            }
            let weak = Arc::downgrade(&pending);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                if let Some(review) = weak.upgrade()
                    && let Some(owner) = review.owner.upgrade()
                    && let Ok(mut pending) = owner.worker_sessions.reviews.lock()
                {
                    pending.retain(|_, current| !Arc::ptr_eq(current, &review));
                }
            });
            Ok(view)
        };
        let approve = |access, resource| publish(access, resource, false);
        let mut response = match self.command {
            #[cfg(target_os = "linux")]
            Command::Tunnel { action } => {
                if endpoint != REMOTE {
                    return Err(denied());
                }
                action.apply(owner, access()?, approve, take, |operation| {
                    tokio::spawn(operation.run());
                })?
            }
            Command::History {} if endpoint == WEB => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::web_history(&store,task)?})
            }
            #[cfg(target_os = "linux")]
            Command::List {} if endpoint == WEB => {
                if !matches!(access()?.scope, Scope::Web | Scope::Link) {
                    return Err(denied());
                }
                let store = owner.store_guard()?;
                web::catalog(&store)?
            }
            #[cfg(target_os = "linux")]
            Command::FollowDocument {
                from_page_id,
                page_id,
                route,
            } => {
                if endpoint != WEB {
                    return Err(denied());
                }
                let access = access()?;
                let input =
                    web::Input::capture(owner, &access, &page_id, Some(&from_page_id), route)?;
                approve(access, Resource::Web(Box::new(input)))?
            }
            #[cfg(target_os = "linux")]
            Command::OpenDocument { page_id, route } => {
                if endpoint != WEB {
                    return Err(denied());
                }
                let access = access()?;
                let input = web::Input::capture(owner, &access, &page_id, None, route)?;
                approve(access, Resource::Web(Box::new(input)))?
            }
            Command::History {} if endpoint == LOCAL_CHAT => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::chat_history(&store,task)?})
            }
            #[cfg(target_os = "linux")]
            Command::List {} if endpoint == LOCAL_CHAT => {
                if access()?.scope != Scope::Chat {
                    return Err(denied());
                }
                chat::available(owner)?
            }
            #[cfg(target_os = "linux")]
            Command::AskPublic { model_id, prompt } => {
                if endpoint != LOCAL_CHAT {
                    return Err(denied());
                }
                let access = access()?;
                let input = chat::Input::capture(owner, &access, &model_id, prompt)?;
                approve(access, Resource::Chat(Box::new(input)))?
            }
            Command::History {} if endpoint == WORKBOOK => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::matching_history(&store,task,[CELLS])?})
            }
            Command::History {} if endpoint == NOTES => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::notes_history(&store,task)?})
            }
            Command::History {} if endpoint == workspace::COMMAND => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::jobs(&store,task)?})
            }
            Command::History {} if endpoint == STORAGE => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::storage_history(&store,task)?})
            }
            Command::History {} if endpoint == REMOTE => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::remote_history(&store,task)?})
            }
            Command::History {} => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::history(&store,task)?})
            }
            Command::List {} if endpoint == NOTES => return Err(denied()),
            Command::SelectNotes { query } => {
                if endpoint != NOTES {
                    return Err(denied());
                }
                let access = access()?;
                let source = notes::Input::capture(owner, &access, query)?;
                approve(access, Resource::Notes(Box::new(source)))?
            }
            Command::List {} if endpoint == workspace::COMMAND => {
                let granted = access()?;
                json!({"status":"recipes","recipes":workspace::recipes(granted.scope)})
            }
            Command::List {} => {
                let granted = access()?;
                let store = owner.store_guard()?;
                let entries = catalog::for_endpoint(endpoint)?
                    .into_iter()
                    .filter(|target| target.scope() == granted.scope)
                    .map(|target| target.preview())
                    .collect::<Vec<_>>();
                json!({"status":"catalog","targets":entries,"route":route::Choice::saved_for(&store,endpoint)?})
            }
            #[cfg(target_os = "linux")]
            Command::BindOracleReader { decision } => {
                if endpoint != COMMAND {
                    return Err(denied());
                }
                let pending = take(&decision.review)?;
                oracle::bind(owner, &pending, decision)?
            }
            #[cfg(target_os = "linux")]
            Command::BindHbaseFlagsReader { decision } => {
                if endpoint != COMMAND {
                    return Err(denied());
                }
                let pending = take(&decision.review)?;
                hbase_flags::bind(owner, &pending, decision)?
            }
            #[cfg(target_os = "linux")]
            Command::BindHbaseReader {
                review,
                target_ref,
                token,
                confirmed,
            } => {
                if endpoint != COMMAND || !confirmed {
                    return Err(denied());
                }
                let pending = take(&review)?;
                hbase::bind(owner, &pending, &target_ref, &token)?;
                json!({"status":"readerBound","review":review,"targetRef":target_ref})
            }
            #[cfg(target_os = "linux")]
            Command::PreviewPublicText { operation_id } => {
                text_handoff::decision(owner, access()?, &operation_id, None)?
            }
            #[cfg(target_os = "linux")]
            Command::AuthorizePublicText {
                operation_id,
                consent,
            } => text_handoff::decision(owner, access()?, &operation_id, Some(consent))?,
            Command::Review {
                target_ref,
                route,
                hash_owner,
                set_owner,
                foreign_key_owner,
                stats_owner,
                mariadb_owner,
                panwei_owner,
                clickhouse_owner,
                starrocks_owner,
                trino_owner,
                presto_owner,
                sqlserver_owner,
                oracle_owner,
                flags_owner,
                paths_owner,
            } => {
                if !matches!(endpoint, COMMAND | REMOTE | STORAGE) {
                    return Err(denied());
                }
                let access = access()?;
                let source = Source::capture_for(owner, &target_ref, endpoint)?;
                if source.target.scope() != access.scope
                    || access.scope == Scope::TunnelHealth
                    || (access.scope == Scope::RedisHashFlags) != hash_owner.is_some()
                    || (access.scope == Scope::RedisSetMembers) != set_owner.is_some()
                    || (access.scope == Scope::PostgresForeignKey) != foreign_key_owner.is_some()
                    || (access.scope == Scope::PostgresStats) != stats_owner.is_some()
                    || (access.scope == Scope::MariaColumns) != mariadb_owner.is_some()
                    || (access.scope == Scope::PanweiColumns) != panwei_owner.is_some()
                    || (access.scope == Scope::ClickhouseColumns) != clickhouse_owner.is_some()
                    || (access.scope == Scope::StarrocksColumns) != starrocks_owner.is_some()
                    || (access.scope == Scope::TrinoColumns) != trino_owner.is_some()
                    || (access.scope == Scope::PrestoColumns) != presto_owner.is_some()
                    || (access.scope == Scope::SqlserverColumns) != sqlserver_owner.is_some()
                    || (access.scope == Scope::OracleColumns) != oracle_owner.is_some()
                    || (access.scope == Scope::HbaseFlags) != flags_owner.is_some()
                    || (access.scope == Scope::ObjectPaths) != paths_owner.is_some()
                {
                    return Err(denied());
                }
                let route = route.resolve(owner)?;
                approve(
                    access,
                    Resource::connection(
                        owner,
                        source,
                        route,
                        hash_owner
                            .or(set_owner)
                            .or(foreign_key_owner)
                            .or(stats_owner)
                            .or(mariadb_owner)
                            .or(panwei_owner)
                            .or(clickhouse_owner)
                            .or(starrocks_owner)
                            .or(trino_owner)
                            .or(presto_owner)
                            .or(sqlserver_owner)
                            .or(oracle_owner)
                            .or(flags_owner)
                            .or(paths_owner),
                    )?,
                )?
            }
            #[cfg(target_os = "linux")]
            Command::SelectedList { selection } => {
                selection.apply(owner, endpoint, task, dispatch, vault)?
            }
            #[cfg(target_os = "linux")]
            Command::PublicRename {
                preview_only,
                preview,
            } => {
                if endpoint != workspace::COMMAND || !preview_only {
                    return Err(denied());
                }
                preview.apply_rename(owner, access()?, approve)?
            }
            #[cfg(target_os = "linux")]
            Command::HeaderDiscovery { discovery } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                discovery.apply(owner, access()?, |access, resource| {
                    publish(access, resource, true)
                })?
            }
            #[cfg(target_os = "linux")]
            Command::HeaderNavigation { navigation } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                navigation.apply(owner, access()?)?
            }
            #[cfg(target_os = "linux")]
            Command::PublicHeader { pair } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                pair.apply(owner, access()?, approve)?
            }
            #[cfg(target_os = "linux")]
            Command::DebugSample { sample } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                sample.apply(owner, access()?, approve, |op| {
                    tokio::spawn(op.run());
                })?
            }
            #[cfg(target_os = "linux")]
            Command::PublicHeaders { set } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                set.apply(owner, access()?, approve)?
            }
            Command::Inspect {
                recipe,
                relative_path,
                project_files,
                query,
            } => {
                if endpoint != workspace::COMMAND {
                    return Err(denied());
                }
                let access = access()?;
                let input =
                    Resource::inspect(&access, recipe, relative_path, query, project_files)?;
                approve(access, input)?
            }
            Command::Dismiss { review } => {
                take(&review)?;
                json!({"status":"dismissed","review":review})
            }
            Command::Start {
                review,
                confirmed: true,
                acknowledge_host_change,
                acknowledge_public_notes,
                acknowledge_public_chat,
                acknowledge_public_document,
                acknowledge_public_link,
                acknowledge_public_release,
                acknowledge_public_text,
                acknowledge_public_hash,
                acknowledge_public_set,
                acknowledge_foreign_key,
                acknowledge_relation_stats,
                acknowledge_mariadb,
                acknowledge_panwei,
                acknowledge_clickhouse,
                acknowledge_starrocks,
                acknowledge_trino,
                acknowledge_presto,
                acknowledge_sqlserver,
                acknowledge_oracle,
                acknowledge_flags,
                acknowledge_paths,
                project_digest,
            } => {
                let approved = take(&review)?;
                if approved.resource.header_digest().is_some()
                    || matches!(approved.access.scope, Scope::TunnelHealth | Scope::Debug)
                {
                    return Err(denied());
                }
                let needs_ack = approved.resource.trust().is_some_and(ssh::Trust::blocked);
                let target = (approved.access.scope == Scope::SftpRelease)
                    .then(|| approved.resource.digest());
                let text_target = (approved.access.scope == Scope::SftpPublicText)
                    .then(|| approved.resource.digest());
                if acknowledge_public_text
                    .as_ref()
                    .map(|c| (c.confirmed, &c.target_ref))
                    != text_target.as_ref().map(|id| (true, id))
                    || acknowledge_public_release
                        .as_ref()
                        .map(|c| (c.confirmed, &c.target_ref))
                        != target.as_ref().map(|id| (true, id))
                    || project_digest.as_deref() != approved.resource.project_digest()
                    || acknowledge_host_change != needs_ack.then_some(true)
                    || acknowledge_public_chat != (endpoint == LOCAL_CHAT).then_some(true)
                    || acknowledge_public_document
                        != (approved.access.scope == Scope::Web).then_some(true)
                    || acknowledge_public_link
                        != (approved.access.scope == Scope::Link).then_some(true)
                    || acknowledge_public_notes != (endpoint == NOTES).then_some(true)
                {
                    return Err(denied());
                }
                let relation =
                    foreign_key::confirm(owner, &approved, acknowledge_foreign_key.as_ref())?;
                let stats =
                    relation_stats::confirm(owner, &approved, acknowledge_relation_stats.as_ref())?;
                let maria = mariadb::confirm(owner, &approved, acknowledge_mariadb.as_ref())?;
                let panwei = panwei::confirm(owner, &approved, acknowledge_panwei.as_ref())?;
                let clickhouse =
                    clickhouse::confirm(owner, &approved, acknowledge_clickhouse.as_ref())?;
                let starrocks =
                    starrocks::confirm(owner, &approved, acknowledge_starrocks.as_ref())?;
                let trino = trino::confirm(owner, &approved, acknowledge_trino.as_ref())?;
                let presto = presto::confirm(owner, &approved, acknowledge_presto.as_ref())?;
                let sqlserver =
                    sqlserver::confirm(owner, &approved, acknowledge_sqlserver.as_ref())?;
                let oracle = oracle::confirm(owner, &approved, acknowledge_oracle.as_ref())?;
                let flags = hbase_flags::confirm(owner, &approved, acknowledge_flags.as_ref())?;
                let paths = objects::paths::confirm(owner, &approved, acknowledge_paths.as_ref())?;
                let hash_target = redis::hash_approval::confirm(
                    owner,
                    &approved,
                    acknowledge_public_hash.as_ref(),
                )?;
                let set_target = redis::set_approval::confirm(
                    owner,
                    &approved,
                    acknowledge_public_set.as_ref(),
                )?;
                let op = Operation::new(approved)?;
                op.start(owner)?;
                let mut view = json!({"status":"started","operationId":op.id,"review":review,"expiresAtMs":op.expires});
                if let Some(reference) = relation {
                    view["foreignKeyTarget"] = json!(reference);
                }
                if let Some(reference) = stats {
                    view["statsTarget"] = json!(reference);
                }
                if let Some(reference) = maria {
                    view["mariadbTarget"] = json!(reference);
                }
                if let Some(reference) = panwei {
                    view["panweiTarget"] = json!(reference);
                }
                if let Some(reference) = clickhouse {
                    view["clickhouseTarget"] = json!(reference);
                }
                if let Some(reference) = starrocks {
                    view["starrocksTarget"] = json!(reference);
                }
                if let Some(reference) = trino {
                    view["trinoTarget"] = json!(reference);
                }
                if let Some(reference) = presto {
                    view["prestoTarget"] = json!(reference);
                }
                if let Some(reference) = sqlserver {
                    view["sqlserverTarget"] = json!(reference);
                }
                if let Some(reference) = oracle {
                    view["oracleTarget"] = json!(reference);
                }
                if let Some(reference) = flags {
                    view["flagsTarget"] = json!(reference);
                }
                if let Some(reference) = paths {
                    view["pathsTarget"] = json!(reference);
                }
                if let Some(reference) = set_target {
                    view["publicSetTarget"] = json!(reference);
                }
                if let Some(reference) = hash_target {
                    view["publicHashTarget"] = json!(reference);
                }
                if let Some(reference) = text_target {
                    view["publicTextTarget"] = json!(reference);
                }
                if let Some(reference) = target {
                    view["publicReleaseTarget"] = json!(reference);
                }
                if let Some(digest) = project_digest {
                    view["projectDigest"] = json!(digest);
                }
                tokio::spawn(op.run());
                view
            }
            Command::Start { .. } => return Err(denied()),
            Command::Cancel { operation_id } => {
                let op = manager.find(dispatch)?.ok_or_else(denied)?;
                if op.approval.access.scope.command() != endpoint
                    || matches!(
                        op.approval.access.scope,
                        Scope::PublicProfile
                            | Scope::PublicProfiles
                            | Scope::PublicDirectory
                            | Scope::TunnelHealth
                            | Scope::WorkbookDifferences
                            | Scope::WordTable
                            | Scope::ArchiveMembers
                            | Scope::Debug
                            | Scope::SelectedList
                    )
                    || op.id != operation_id
                    || op.approval.access.task != *task
                    || op.approval.access.vault != vault
                {
                    return Err(denied());
                }
                let state = owner.commit_admitted(endpoint, vault, |s| {
                    let state = if op.data.lock().map_err(|_| denied())?.is_some() {
                        "revoked"
                    } else {
                        "cancelling"
                    };
                    op.cancel();
                    op.transition(s, state)?;
                    Ok(state)
                })?;
                // An unread result no longer owns any network I/O. After the
                // revocation commits, let the owner start another review right
                // away. A late finish only releases its own operation. Pending
                // I/O must keep the dispatch until cancellation has settled.
                if state == "revoked" {
                    manager.release(&op);
                }
                json!({"status":state,"operationId":operation_id})
            }
        };
        let _guard = owner.authority_guard(endpoint, vault)?;
        response["generation"] = json!(self.generation);
        response["taskId"] = json!(task);
        response["dispatchId"] = json!(self.dispatch_id);
        Ok(response)
    }
}

#[path = "receipt_endpoints.rs"]
mod endpoints;
pub(crate) use endpoints::{
    execute, execute_chat, execute_notes, execute_remote, execute_storage, execute_web,
    execute_workspace,
};

async fn execute_for(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
    endpoint: &'static str,
) -> Result<Value> {
    if window != "main" || !cfg!(target_os = "linux") {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(endpoint)?;
    tokio::task::spawn_blocking(move || request.apply_for(&owner, epoch, endpoint))
        .await
        .map_err(|_| unavailable())?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReleaseConsent {
    confirmed: bool,
    target_ref: String,
}

fn release_consent<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<ReleaseConsent>, D::Error> {
    ReleaseConsent::deserialize(d).map(Some)
}
