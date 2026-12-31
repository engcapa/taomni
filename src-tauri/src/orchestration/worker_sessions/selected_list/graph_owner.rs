//! An explicit set of entry files, one exact next header per decision,
//! then a separate comparison of the complete graph before distribution.
use super::*;
use workspace::include_graph::Index;

#[derive(Deserialize)]
#[serde(transparent)]
pub(in crate::orchestration::worker_sessions) struct GraphRequest(Envelope<GraphStep>);

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum GraphStep {
    Begin {
        entries: Vec<String>,
        maximum: u8,
        inspect_entries: bool,
    },
    Read {
        review: String,
        digest: String,
        ordinal: u8,
        relative: String,
        inspect_header: bool,
    },
    Start {
        review: String,
        digest: String,
        graph: Value,
        public_graph: bool,
        share_once: bool,
    },
    Dismiss {
        review: String,
    },
    Cancel {
        operation_id: String,
    },
    History {},
}

impl GraphRequest {
    pub(in crate::orchestration::worker_sessions) fn apply(
        self,
        service: &Arc<OrchestrationService>,
        endpoint: &str,
        task: &str,
        dispatch: &str,
        vault: u64,
    ) -> Result<Value> {
        self.0.call(service, endpoint, task, dispatch, vault)
    }
}

impl Decision for GraphStep {
    const SCOPE: Scope = Scope::IncludeGraph;

    fn execute(self, owner: &Owner<'_>) -> Result<Value> {
        match self {
            Self::Begin {
                entries,
                maximum,
                inspect_entries: true,
            } => {
                let (access, stamp) = owner.load()?;
                let window = Window::new(
                    &access,
                    access.deadline.min(now_ms().saturating_add(60_000)),
                )?;
                let target = access.worktree.as_ref().ok_or_else(denied)?;
                let index = Index::begin(target, access.vault, entries, maximum, || {
                    owner.before_open(&access, &stamp, window)
                })?;
                owner.graph_review(access, stamp, window, index)
            }
            Self::Read {
                review,
                digest,
                ordinal,
                relative,
                inspect_header: true,
            } => {
                let held = owner.take(&review)?;
                let input = held.selected()?;
                let Snapshot::Graph(prior) = &input.snapshot else {
                    return Err(denied());
                };
                if input.digest != digest || !input.live() {
                    return Err(denied());
                }
                owner.before_open(&held.access, &input.registration, input.window)?;
                // Retain the previous file pins through the complete next
                // capture. Renew neither the lease nor the decision deadline.
                let next = prior.advance(&input.target, input.vault, ordinal, &relative, || {
                    owner.before_open(&held.access, &input.registration, input.window)
                })?;
                owner.graph_review(
                    held.access.clone(),
                    input.registration.clone(),
                    input.window,
                    next,
                )
            }
            Self::Start {
                review,
                digest,
                graph,
                public_graph: true,
                share_once: true,
            } => {
                let held = owner.take(&review)?;
                let input = held.selected()?;
                let Snapshot::Graph(index) = &input.snapshot else {
                    return Err(denied());
                };
                if !index.complete() || input.digest != digest || graph != index.view() {
                    return Err(denied());
                }
                owner.activate(held, review, digest)
            }
            Self::Dismiss { review } => {
                owner.take(&review)?;
                Ok(json!({"status":"dismissed","review":review}))
            }
            Self::Cancel { operation_id } => owner.cancel(operation_id),
            Self::History {} => owner.history(),
            _ => Err(denied()),
        }
    }
}

impl Owner<'_> {
    fn before_open(&self, access: &Access, stamp: &str, window: Window) -> Result<()> {
        if !window.live() || self.service.worker_sessions.find(self.dispatch)?.is_some() {
            return Err(denied());
        }
        {
            let store = self.service.store_guard()?;
            access.verify(self.service, &store)?;
            if stamp != registration(&store, access)? {
                return Err(denied());
            }
        }
        let _guard = self
            .service
            .authority_guard(workspace::COMMAND, self.vault)?;
        self.service
            .with_owner_subscription(self.subscription, || Ok(()))
    }

    fn graph_review(
        &self,
        access: Access,
        stamp: String,
        window: Window,
        index: Index,
    ) -> Result<Value> {
        let descriptor = json!([
            "taomni.workspace.include-graph.v1",
            Uuid::new_v4().to_string(),
            self.subscription,
            stamp,
            window.expires,
            index.binding()
        ]);
        let input = Input::protect(
            &access,
            self.subscription.to_owned(),
            stamp,
            window,
            Snapshot::Graph(Box::new(index)),
            descriptor,
        )?;
        self.publish(access, input)
    }

    // Durable confirmation of a local check, not approval for a Worker to
    // collect anything. No source, path, header name or graph is recorded.
    pub(super) fn record_graph_read(&self, review: &Review, index: &Index) -> Result<()> {
        let policy = if index.entry_review() {
            "worker.workspace.include-graph.entries.v1"
        } else {
            "worker.workspace.include-graph.header.v1"
        };
        self.service
            .commit_admitted(workspace::COMMAND, self.vault, |store| {
                review.verify(self.service, store)?;
                self.service.with_owner_subscription(self.subscription, || {
                    let count=store.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main',?2,'confirmed','checked',?3)",
                    params![format!("graph.{}",Uuid::new_v4().simple()),policy,now_ms()]
                ).map_err(|_|denied())?;
                    if count != 1 {
                        return Err(denied());
                    }
                    Ok(())
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1266_include_graph_binds_wall_time_and_monotonic_deadline_even_after_clock_rollback() {
        let now = now_ms();
        let current = Window {
            began: now - 5000,
            expires: now + 30000,
            deadline: Instant::now() + Duration::from_secs(30),
        };
        assert!(current.live());
        assert!(
            !Window {
                began: now + 10000,
                ..current
            }
            .live()
        );
        assert!(
            !Window {
                expires: now,
                ..current
            }
            .live()
        );
        assert!(
            !Window {
                deadline: Instant::now(),
                ..current
            }
            .live()
        );
    }
}
