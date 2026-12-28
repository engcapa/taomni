//! The resource is chosen by Core when the owner reviews a request. A
//! workspace review has no database route, and a database review has no
//! executable source or ability to select a tool.
use super::*;

pub(super) struct Remote {
    pub source: Source,
    pub route: Route,
}

pub(super) enum Resource {
    Database(Box<Remote>),
    #[cfg(target_os = "linux")]
    Workspace(Box<workspace::Input>),
}

impl Resource {
    pub(super) fn database(source: Source, route: Route) -> Self {
        Self::Database(Box::new(Remote { source, route }))
    }

    pub(super) fn inspect(
        access: &Access,
        recipe: workspace::Recipe,
        path: String,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        return Ok(Self::Workspace(Box::new(workspace::Input::capture(
            access, recipe, path,
        )?)));
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (access, recipe, path);
            Err(denied())
        }
    }

    pub(super) fn digest(&self) -> String {
        match self {
            Self::Database(remote) => remote.source.target.digest(),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.digest(),
        }
    }

    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Database(remote) => remote.source.target.scope(),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.recipe.scope(),
        }
    }

    pub(super) fn response(&self, id: &str, output: &Projection) -> Result<Value> {
        match (self, output) {
            #[cfg(target_os = "linux")]
            (Self::Workspace(input), Projection::Process { recipe, exit })
                if input.recipe == *recipe =>
            {
                Ok(
                    json!({"operationId":id,"action":self.scope().action(),"recipe":recipe,"exitCode":exit}),
                )
            }
            (Self::Database(remote), _) => output.response(&remote.source.target, id),
            #[cfg(target_os = "linux")]
            _ => Err(denied()),
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        match self {
            Self::Database(remote) => {
                remote.source.check()?;
                remote.route.check()
            }
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => input.check(),
        }
    }

    pub(super) fn opened(&self, s: &OrchestrationStore, id: &str, now: i64) -> Result<()> {
        match self {
            Self::Database(remote) => remote.route.choice.save(s, now),
            #[cfg(target_os = "linux")]
            Self::Workspace(input) => {
                s.conn
                    .execute(
                        "INSERT INTO workspace_jobs(operation_id,recipe) VALUES(?1,?2)",
                        rusqlite::params![id, input.recipe.id()],
                    )
                    .map_err(|_| denied())?;
                Ok(())
            }
        }
    }
}

impl Review {
    pub(super) fn remote(&self) -> std::result::Result<&Remote, Failure> {
        match &self.resource {
            Resource::Database(remote) => Ok(remote.as_ref()),
            #[cfg(target_os = "linux")]
            Resource::Workspace(_) => Err(Failure::Revoked),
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
            Resource::Database(remote) => remote.route.while_current(&remote.source, action),
            #[cfg(target_os = "linux")]
            Resource::Workspace(input) => {
                input.check()?;
                action()
            }
        }
    }

    pub(super) fn preview(&self) -> Value {
        let mut view = json!({"status":"review","review":self.token,"expiresAtMs":self.expires});
        match &self.resource {
            Resource::Database(remote) => {
                view["target"] = remote.source.target.preview();
                view["route"] = json!(remote.route.choice);
            }
            #[cfg(target_os = "linux")]
            Resource::Workspace(input) => view["target"] = input.preview(),
        }
        view
    }
}
