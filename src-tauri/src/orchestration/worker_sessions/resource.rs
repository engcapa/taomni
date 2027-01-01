//! The resource is chosen by Core when the owner reviews a request. A
//! local workspace job never receives a connection or a remote identity.
use super::*;

pub(super) struct Remote {
    pub source: Source,
    pub route: Route,
    pub trust: Option<ssh::Trust>,
    pub tunnel: Option<Box<tunnel::Grant>>,
    pub selection_grant: Option<selection_approval::Grant>,
}

pub(super) enum Resource {
    #[cfg(target_os = "linux")]
    Chat(Box<chat::Input>),
    #[cfg(target_os = "linux")]
    Web(Box<web::Input>),
    Connection(Box<Remote>),
    #[cfg(target_os = "linux")]
    PublicProfile(Box<dev_profiles::disclosure::Input>),
    Workbook(Box<workbook::Input>),
    Notes(Box<notes::Input>),
    #[cfg(target_os = "linux")]
    Workspace(Box<workspace::Input>),
    #[cfg(target_os = "linux")]
    WorktreeSelection(Box<selected_list::Input>),
    #[cfg(target_os = "linux")]
    Debug(Box<workspace::debug::Plan>),
}

impl Resource {
    pub(super) fn connection(
        owner: &OrchestrationService,
        source: Source,
        route: Route,
        selection_owner: Option<String>,
    ) -> Result<Self> {
        let trust = if source.target.engine.remote() {
            let s = owner.store_guard()?;
            Some(ssh::Trust::read(&s, &source.target)?)
        } else {
            None
        };
        let selection_grant =
            selection_approval::Grant::new(owner, &source.target, selection_owner)?;
        Ok(Self::Connection(Box::new(Remote {
            selection_grant,
            tunnel: None,
            source,
            route,
            trust,
        })))
    }

    pub(super) fn trust(&self) -> Option<&ssh::Trust> {
        match self {
            Self::Notes(_) | Self::Workbook(_) => None,
            Self::Connection(remote) => remote.trust.as_ref(),
            #[cfg(target_os = "linux")]
            Self::Chat(_)
            | Self::Web(_)
            | Self::Workspace(_)
            | Self::Debug(_)
            | Self::WorktreeSelection(_)
            | Self::PublicProfile(_) => None,
        }
    }

    pub(super) fn inspect(
        access: &Access,
        recipe: workspace::Recipe,
        path: String,
        query: Option<workspace::Query>,
        project: Option<Vec<String>>,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        return Ok(Self::Workspace(Box::new(workspace::Input::capture(
            access, recipe, path, query, project,
        )?)));
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (access, recipe, path, query, project);
            Err(denied())
        }
    }

    pub(super) fn header_digest(&self) -> Option<&str> {
        #[cfg(target_os = "linux")]
        if let Self::Workspace(input) = self {
            return input.header_digest();
        }
        None
    }

    pub(super) fn claim_view(&self) -> Option<&'static str> {
        if let Self::Connection(remote) = self
            && remote.source.target.scope() == Scope::SshTree
            && remote
                .source
                .target
                .ssh
                .as_ref()
                .is_some_and(|pin| pin.tree_directory.is_some())
        {
            return Some(ssh::tree::SUBTREE);
        }
        #[cfg(target_os = "linux")]
        if let Self::Debug(plan) = self
            && plan.is_series()
        {
            return Some("debugSteps");
        }
        self.header_view()
    }

    pub(super) fn header_view(&self) -> Option<&'static str> {
        #[cfg(target_os = "linux")]
        if let Self::Workspace(input) = self
            && input.header_digest().is_some()
        {
            return Some(
                if input.has_headers() && input.recipe.scope() == Scope::Rename {
                    "publicRename"
                } else if input.has_headers() {
                    "publicHeaders"
                } else {
                    "publicHeader"
                },
            );
        }
        None
    }

    pub(super) fn project_digest(&self) -> Option<&str> {
        #[cfg(target_os = "linux")]
        if let Self::Workspace(input) = self {
            return input.project_digest();
        }
        None
    }

    pub(super) fn digest(&self) -> String {
        match self {
            #[cfg(target_os = "linux")]
            Self::PublicProfile(input) => input.digest(),
            Self::Workbook(input) => input.digest(),
            Self::Notes(input) => input.digest(),
            Self::Connection(remote) => remote.source.target.digest(),
            #[cfg(target_os = "linux")]
            Self::Chat(input) => input.digest(),
            #[cfg(target_os = "linux")]
            Self::Web(input) => input.digest(),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.digest(),
            #[cfg(target_os = "linux")]
            Self::Debug(plan) => plan.digest(),
            #[cfg(target_os = "linux")]
            Self::WorktreeSelection(input) => input.digest(),
        }
    }

    pub(super) fn scope(&self) -> Scope {
        match self {
            #[cfg(target_os = "linux")]
            Self::PublicProfile(input) => input.scope(),
            Self::Workbook(input) => input.scope(),
            Self::Notes(input) => input.scope,
            Self::Connection(remote) => remote.source.target.scope(),
            #[cfg(target_os = "linux")]
            Self::Chat(_) => Scope::Chat,
            #[cfg(target_os = "linux")]
            Self::Web(input) => input.scope(),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.recipe.scope(),
            #[cfg(target_os = "linux")]
            Self::Debug(_) => Scope::Debug,
            #[cfg(target_os = "linux")]
            Self::WorktreeSelection(input) => input.scope(),
        }
    }

    pub(super) fn response(&self, id: &str, output: &Projection) -> Result<Value> {
        match (self, output) {
            #[cfg(target_os = "linux")]
            (Self::Workspace(input), Projection::Process { recipe, exit })
                if input.recipe == *recipe && !input.recipe.scope().language() =>
            {
                Ok(
                    json!({"operationId":id,"action":self.scope().action(),"recipe":recipe,"exitCode":exit}),
                )
            }
            #[cfg(target_os = "linux")]
            (Self::Workspace(input), Projection::Language(answer)) => answer.response(input, id),
            #[cfg(target_os = "linux")]
            (Self::Debug(plan), Projection::Debug(answer)) => plan.response(id, answer),
            #[cfg(target_os = "linux")]
            (Self::WorktreeSelection(input), Projection::WorktreeSelection(proof)) => {
                input.response(id, proof)
            }
            #[cfg(target_os = "linux")]
            (Self::Chat(input), Projection::Chat(answer)) => input.response(id, answer),
            #[cfg(target_os = "linux")]
            (Self::Web(input), Projection::Web(snapshot)) => input.response(id, snapshot),
            #[cfg(target_os = "linux")]
            (Self::PublicProfile(input), _) => input.response(id, output),
            (Self::Workbook(input), _) => input.response(id, output),
            (Self::Notes(input), _) => input.response(id, output),
            (Self::Connection(remote), _) => output.response(&remote.source.target, id),
            #[cfg(target_os = "linux")]
            _ => Err(denied()),
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::PublicProfile(input) => input.check(),
            Self::Workbook(input) => input.check(),
            Self::Notes(input) => input.check(),
            Self::Connection(remote) => {
                remote.source.check()?;
                remote.route.check()
            }
            #[cfg(target_os = "linux")]
            Self::Chat(input) => input.check(),
            #[cfg(target_os = "linux")]
            Self::Web(input) => input.check(),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.check(),
            #[cfg(target_os = "linux")]
            Self::Debug(plan) => plan.check(),
            #[cfg(target_os = "linux")]
            Self::WorktreeSelection(input) => input.check(),
        }
    }

    pub(super) fn opened(&self, s: &OrchestrationStore, id: &str, now: i64) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::PublicProfile(input) => input.opened(s, id, now),
            Self::Workbook(input) => input.opened(s, id, now),
            Self::Notes(_) => Ok(()),
            #[cfg(target_os = "linux")]
            Self::Chat(_) => Ok(()),
            #[cfg(target_os = "linux")]
            Self::Web(input) => input.save(s, now),
            Self::Connection(remote) => {
                if let Some(grant) = &remote.selection_grant {
                    grant.opened(id)?;
                }
                if let Some(tunnel) = &remote.tunnel {
                    tunnel.opened(id)?;
                }
                remote.route.choice.save_for(s, self.scope().command(), now)
            }
            #[cfg(target_os = "linux")]
            Self::Debug(plan) => plan.opened(id),
            #[cfg(target_os = "linux")]
            Self::WorktreeSelection(input) => input.opened(id),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => {
                s.conn
                    .execute(
                        "INSERT INTO workspace_jobs(operation_id,recipe) VALUES(?1,?2)",
                        rusqlite::params![id, input.recipe.id()],
                    )
                    .map_err(|_| denied())?;
                input.header_opened(s, id, now)
            }
        }
    }
}

impl Review {
    pub(super) fn receipt_policy(&self) -> &'static str {
        if self.access.scope == Scope::Debug && self.resource.claim_view() == Some("debugSteps") {
            return "worker.debug.c-steps.v1";
        }
        if self.access.scope == Scope::Rename && self.resource.header_view() == Some("publicRename")
        {
            return "worker.language.headers.rename-preview.v1";
        }
        if self.resource.header_view() == Some("publicHeaders") {
            match self.access.scope {
                Scope::Definition => return "worker.language.headers.definition.v1",
                Scope::References => return "worker.language.headers.references.v1",
                _ => {}
            }
        }
        if self.resource.header_view() == Some("publicHeader") {
            match self.access.scope {
                Scope::Definition => return "worker.language.header.definition.v1",
                Scope::References => return "worker.language.header.references.v1",
                _ => {}
            }
        }
        self.access.scope.policy()
    }

    pub(super) fn verify(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
    ) -> Result<()> {
        self.access.verify(owner, s)?;
        #[cfg(target_os = "linux")]
        if let Resource::WorktreeSelection(input) = &self.resource {
            input.verify(owner, s, &self.access)?;
        }
        #[cfg(target_os = "linux")]
        if let Resource::Debug(plan) = &self.resource {
            plan.verify_owner(owner)?;
        }
        if self.access.scope == Scope::TunnelHealth {
            self.tunnel()?.verify(owner)?;
        }
        if self.access.scope.bound_selection() {
            self.remote()
                .map_err(|_| denied())?
                .selection_grant
                .as_ref()
                .ok_or_else(denied)?
                .verify(owner)?;
        }
        #[cfg(target_os = "linux")]
        if let Resource::Workspace(input) = &self.resource {
            input.verify_pair_authority(owner, s, &self.access, self.receipt_policy())?;
        }
        #[cfg(target_os = "linux")]
        if let Resource::PublicProfile(input) = &self.resource {
            input.verify(owner, s, &self.access)?;
        }
        if let Resource::Workbook(input) = &self.resource {
            input.verify(owner, s, &self.access)?;
        }
        if let Some(trust) = self.resource.trust() {
            trust.verify(s)?;
        }
        Ok(())
    }

    pub(super) fn remote(&self) -> std::result::Result<&Remote, Failure> {
        match &self.resource {
            Resource::Notes(_) | Resource::Workbook(_) => Err(Failure::Revoked),
            Resource::Connection(remote) => Ok(remote.as_ref()),
            #[cfg(target_os = "linux")]
            Resource::Chat(_)
            | Resource::Web(_)
            | Resource::Workspace(_)
            | Resource::Debug(_)
            | Resource::WorktreeSelection(_)
            | Resource::PublicProfile(_) => Err(Failure::Revoked),
        }
    }
    #[cfg(target_os = "linux")]
    pub(super) fn input(&self) -> std::result::Result<&workspace::Input, Failure> {
        match &self.resource {
            Resource::Workspace(input) => Ok(input.as_ref()),
            _ => Err(Failure::Revoked),
        }
    }
    pub(super) fn while_current<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        let _reader = self.gate.lock().map_err(|_| denied())?;
        if self.access.scope != self.resource.scope() {
            return Err(denied());
        }
        match &self.resource {
            #[cfg(target_os = "linux")]
            Resource::PublicProfile(input) => input.while_current(action),
            Resource::Workbook(input) => input.while_current(action),
            Resource::Notes(input) => input.while_current(action),
            Resource::Connection(remote) => remote.route.while_current(&remote.source, action),
            #[cfg(target_os = "linux")]
            Resource::Chat(input) => {
                input.check()?;
                action()
            }
            #[cfg(target_os = "linux")]
            Resource::Web(input) => input.while_current(action),
            #[cfg(target_os = "linux")]
            Resource::WorktreeSelection(input) => {
                input.check()?;
                action()
            }
            #[cfg(target_os = "linux")]
            Resource::Debug(plan) => {
                plan.recheck()?;
                action()
            }
            #[cfg(target_os = "linux")]
            Resource::Workspace(input) => {
                input.check()?;
                input.recheck_pair()?;
                action()
            }
        }
    }

    pub(super) fn preview(&self) -> Value {
        let mut view = json!({"status":"review","review":self.token,"expiresAtMs":self.expires});
        match &self.resource {
            // Private selections use their dedicated, subscription-bound main window.
            #[cfg(target_os = "linux")]
            Resource::PublicProfile(_) => return Value::Null,
            Resource::Workbook(_) => return Value::Null,
            Resource::Notes(input) => view["target"] = input.preview(),
            Resource::Connection(remote) => {
                if remote.source.needs_reader {
                    view["status"] = json!("readerTokenRequired");
                }
                if let Some(grant) = &remote.selection_grant {
                    let key = match self.access.scope {
                        Scope::RedisSetMembers => "setOwner",
                        Scope::RedisPublicScores => "scoreOwner",
                        Scope::RedisHashFlags => "hashOwner",
                        Scope::PostgresForeignKey => "foreignKeyOwner",
                        Scope::PostgresStats => "statsOwner",
                        Scope::MariaColumns => "mariadbOwner",
                        Scope::PanweiColumns => "panweiOwner",
                        Scope::ClickhouseColumns => "clickhouseOwner",
                        Scope::StarrocksColumns => "starrocksOwner",
                        Scope::TrinoColumns => "trinoOwner",
                        Scope::PrestoColumns => "prestoOwner",
                        Scope::SqlserverColumns => "sqlserverOwner",
                        Scope::OracleColumns => "oracleOwner",
                        Scope::HbaseFlags => "flagsOwner",
                        Scope::ObjectPaths => "pathsOwner",
                        Scope::SshTree => "treeOwner",
                        _ => return Value::Null,
                    };
                    view[key] = json!(grant.subscriber());
                }
                if let Some(tunnel) = &remote.tunnel {
                    view["tunnelOwner"] = json!(tunnel.subscriber());
                }
                view["target"] = remote.source.target.preview();
                view["route"] = json!(remote.route.choice);
                if let Some(trust) = &remote.trust {
                    view["hostChanged"] = json!(trust.blocked());
                }
            }
            #[cfg(target_os = "linux")]
            Resource::Chat(input) => view["target"] = input.preview(),
            #[cfg(target_os = "linux")]
            Resource::Web(input) => {
                view["target"] = input.preview();
                view["route"] = json!(input.route.choice);
            }
            #[cfg(target_os = "linux")]
            Resource::Workspace(input) => view["target"] = input.preview(),
            #[cfg(target_os = "linux")]
            Resource::Debug(plan) => view["target"] = plan.preview(),
            #[cfg(target_os = "linux")]
            Resource::WorktreeSelection(_) => return Value::Null,
        }
        view
    }
}
