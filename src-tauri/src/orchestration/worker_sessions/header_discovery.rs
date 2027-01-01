//! The main owner can inspect a bounded include tree one file at a time.
//! Intermediate tickets can never reserve or start a workspace operation.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    subscription_id: String,
    #[serde(default, deserialize_with = "affirmative")]
    preview_only: bool,
    command: Command,
}

// A query never accepts the preview flag, including null or false. A
// rename must explicitly opt in on every transition, including discard.
fn affirmative<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    if bool::deserialize(d)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("expected a read-only preview"))
    }
}

impl Request {
    fn permits(&self, scope: Scope) -> bool {
        match scope {
            Scope::Rename => self.preview_only,
            Scope::Definition | Scope::References => !self.preview_only,
            _ => false,
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Begin {
        recipe: workspace::Recipe,
        relative_path: String,
        query: workspace::Query,
        limit: u8,
        public_source: bool,
    },
    Read {
        review: String,
        index_digest: String,
        ordinal: u8,
        parent: u8,
        name: String,
        public_header: bool,
    },
    Finish {
        review: String,
        index_digest: String,
        confirmed_index: bool,
    },
    Discard {
        review: String,
        index_digest: String,
    },
}

impl Review {
    pub(super) fn indexing(&self) -> bool {
        matches!(&self.resource,Resource::Workspace(input) if input.discovery_deadline().is_some())
    }
}

impl Manager {
    // The dispatch, owner, source ticket and digest must all agree before
    // an old cancellation is allowed to touch the current review.
    fn take_index(
        &self,
        current: &Access,
        sub: &str,
        token: &str,
        digest: &str,
    ) -> Result<Arc<Review>> {
        let mut pending = self.reviews.lock().map_err(|_| denied())?;
        let prior = pending.get(&current.dispatch).ok_or_else(denied)?;
        if prior.expires <= now_ms()
            || prior.token != token
            || !prior
                .input()
                .map_err(|_| denied())?
                .discovery_matches(sub, digest)
        {
            return Err(denied());
        }
        prior.access.verify_current(current.clone())?;
        pending.remove(&current.dispatch).ok_or_else(denied)
    }
}

fn take(
    owner: &OrchestrationService,
    current: &Access,
    sub: &str,
    token: &str,
    digest: &str,
) -> Result<(Access, workspace::Input, i64)> {
    let review = owner
        .worker_sessions
        .take_index(current, sub, token, digest)?;
    review.check()?;
    if review.expires <= now_ms() {
        return Err(denied());
    }
    let approval = Arc::try_unwrap(review).map_err(|_| denied())?;
    let Resource::Workspace(input) = approval.resource else {
        return Err(denied());
    };
    Ok((approval.access, *input, approval.expires))
}

// No file content, location, query, path or reusable authority in the audit.
// A local check is distinct from the later, independently approved execution.
fn checked(owner: &OrchestrationService, access: &Access, sub: &str, source: bool) -> Result<()> {
    owner.commit_admitted(workspace::COMMAND, access.vault, |store| {
        access.verify(owner, store)?;
        owner.with_owner_subscription(sub, || {
            let id = format!("headers.{}", Uuid::new_v4().simple());
            let policy = match (access.scope, source) {
                (Scope::Rename, true) => "worker.language.discovery.rename.source.v1",
                (Scope::Rename, false) => "worker.language.discovery.rename.header.v1",
                (_, true) => "worker.language.discovery.source.v1",
                (_, false) => "worker.language.discovery.header.v1",
            };
            let count = store
                .conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,'desktop:main',?2,'confirmed','checked',?3)",
                    rusqlite::params![id, policy, now_ms()],
                )
                .map_err(|_| denied())?;
            if count != 1 {
                return Err(denied());
            }
            Ok(())
        })
    })
}

impl Request {
    pub(super) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        access: Access,
        publish: impl FnOnce(Access, Resource) -> Result<Value>,
    ) -> Result<Value> {
        let sub = &self.subscription_id;
        let manager = &owner.worker_sessions;
        if owner.is_read_only()
            || sub.is_empty()
            || sub.len() > 128
            || !self.permits(access.scope)
            || manager.find(&access.dispatch)?.is_some()
        {
            return Err(denied());
        }
        let vault = access.vault;
        owner.with_owner_subscription(sub, || Ok(()))?;
        if let Command::Discard {
            review,
            index_digest,
        } = &self.command
        {
            // No reread is required to forget this exact pending index.
            manager.take_index(&access, sub, review, index_digest)?;
            let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
            return owner.with_owner_subscription(sub, || {
                Ok(json!({"status":"discarded","review":review,"subscriptionId":sub}))
            });
        }
        let (access, input, decision) = match self.command {
            Command::Begin {
                recipe,
                relative_path,
                query,
                limit,
                public_source: true,
            } => {
                if manager
                    .reviews
                    .lock()
                    .map_err(|_| denied())?
                    .get(&access.dispatch)
                    .is_some_and(|prior| prior.expires > now_ms())
                {
                    return Err(denied());
                }
                let input = workspace::Input::discover(
                    &access,
                    recipe,
                    relative_path,
                    query,
                    sub.clone(),
                    limit,
                )?;
                (access, input, Some(true))
            }
            Command::Read {
                review,
                index_digest,
                ordinal,
                parent,
                name,
                public_header,
            } => {
                let (original, input, until) = take(owner, &access, sub, &review, &index_digest)?;
                if !public_header {
                    return Err(denied());
                }
                let next = input.discover_more(ordinal, parent, &name, || {
                    if until <= now_ms() || manager.find(&original.dispatch)?.is_some() {
                        return Err(denied());
                    }
                    {
                        let store = owner.store_guard()?;
                        original.verify(owner, &store)?;
                    }
                    let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
                    owner.with_owner_subscription(sub, || Ok(()))
                })?;
                if until <= now_ms() {
                    return Err(denied());
                }
                (original, next, Some(false))
            }
            Command::Finish {
                review,
                index_digest,
                confirmed_index,
            } => {
                let (original, input, until) = take(owner, &access, sub, &review, &index_digest)?;
                if !confirmed_index {
                    return Err(denied());
                }
                let sealed = input.resolve_discovered(&original)?;
                if until <= now_ms() {
                    return Err(denied());
                }
                (original, sealed, None)
            }
            _ => return Err(denied()),
        };
        if manager.find(&access.dispatch)?.is_some() {
            return Err(denied());
        }
        if let Some(source) = decision {
            checked(owner, &access, sub, source)?;
        }
        let agent = access.agent.clone();
        let run = access.run.clone();
        let dispatch = access.dispatch.clone();
        let mut result = publish(access, Resource::Workspace(Box::new(input)))?;
        let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
        owner.with_owner_subscription(sub, || {
            if manager.find(&dispatch)?.is_some()
                || result["expiresAtMs"]
                    .as_i64()
                    .is_none_or(|expires| expires <= now_ms())
            {
                return Err(denied());
            }
            if decision.is_some() {
                result["status"] = json!("dependencies");
            }
            result["subscriptionId"] = json!(sub);
            result["agentId"] = json!(agent);
            result["runId"] = json!(run);
            Ok(result)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn valid(command: Value) -> bool {
        serde_json::from_value::<Request>(json!({"subscriptionId":"main","command":command}))
            .is_ok()
    }

    #[test]
    fn r1731_discovery_requires_the_exact_preview_mode_at_every_transition() {
        let lookup = Scope::Definition;
        for kind in [
            json!({"type":"begin","recipe":"cpp-definition","relativePath":"source.cpp","limit":1,
                "query":{"identifier":"total","position":{"line":1,"character":5},"dryRun":false},
                "publicSource":true}),
            json!({"type":"read","ordinal":1,"parent":0,"name":"sum.hpp",
                "review":"ticket","indexDigest":"proof","publicHeader":true}),
            json!({"type":"finish","review":"ticket","indexDigest":"proof","confirmedIndex":true}),
            json!({"type":"discard","review":"ticket","indexDigest":"proof"}),
        ] {
            let mut wire = json!({"subscriptionId":"main","command":kind});
            let plain: Request = serde_json::from_value(wire.clone()).unwrap();
            assert!(plain.permits(lookup) && plain.permits(Scope::References));
            assert!(!plain.permits(Scope::Rename));
            for bad in [Value::Null, json!(false), json!(1), json!("true")] {
                wire["previewOnly"] = bad;
                assert!(serde_json::from_value::<Request>(wire.clone()).is_err());
            }
            wire["previewOnly"] = json!(true);
            let flagged: Request = serde_json::from_value(wire.clone()).unwrap();
            assert!(flagged.permits(Scope::Rename));
            assert!(!flagged.permits(lookup) && !flagged.permits(Scope::References));
            for k in ["write", "apply", "autoApprove", "headerNames"] {
                let mut forged = wire.clone();
                forged[k] = json!(true);
                assert!(serde_json::from_value::<Request>(forged).is_err());
            }
        }
    }

    #[test]
    fn r1016_discovery_requests_cannot_submit_paths_after_begin_or_general_commands() {
        let query =
            json!({"identifier":"total","position":{"line":1,"character":20},"dryRun":false});
        let begin = json!({"type":"begin","recipe":"cpp-definition","relativePath":"src/example.cpp",
            "query":query,"limit":2,"publicSource":true});
        let next = json!({"type":"read","ordinal":1,"parent":0,"name":"bridge.hpp",
            "review":"ticket","indexDigest":"proof","publicHeader":true});
        let finish =
            json!({"type":"finish","review":"ticket","indexDigest":"proof","confirmedIndex":true});
        let discard = json!({"type":"discard","review":"ticket","indexDigest":"proof"});
        for command in [&begin, &next, &finish, &discard] {
            assert!(valid(command.clone()));
            for key in [
                "path",
                "args",
                "files",
                "headerNames",
                "directory",
                "cwd",
                "routes",
                "start",
                "environment",
                "scan",
                "headers",
                "text",
                "autoApprove",
            ] {
                let mut altered = command.clone();
                altered[key] = json!("extra");
                assert!(!valid(altered));
            }
        }
        for command in [next, finish, discard] {
            for key in ["relativePath", "recipe", "query", "limit"] {
                let mut altered = command.clone();
                altered[key] = begin[key].clone();
                assert!(!valid(altered));
            }
        }
        let mut over = begin;
        over["limit"] = json!(256);
        assert!(!valid(over));
        assert!(!valid(
            json!({"type":"start","review":"ticket","confirmed":true})
        ));
    }
}
