//! Bind a remote equality result before it leaves the driver. No actor
//! can choose a different review, operation or target for the same bit.
use super::{Failure, Projection, Review, Scope};
use crate::orchestration::worker_sessions::{self as sessions, catalog::Target, denied};
use serde_json::{Value, json};
use std::sync::Arc;
use zeroize::Zeroizing;

pub(in crate::orchestration::worker_sessions) struct Comparison {
    scope: Scope,
    ticket: Zeroizing<String>,
    operation: String,
    target: String,
    same: bool,
}

fn supported(scope: Scope) -> bool {
    matches!(
        scope,
        Scope::SshRevision | Scope::SshTree | Scope::SftpVerify
    )
}

impl Comparison {
    fn capture(review: &Review, scope: Scope, operation: String, same: bool) -> Self {
        Self {
            scope,
            ticket: Zeroizing::new(review.token.clone()),
            operation,
            target: review.resource.digest(),
            same,
        }
    }

    fn matches(&self, target: &Target, operation: &str) -> bool {
        supported(self.scope)
            && self.scope == target.scope()
            && !operation.is_empty()
            && self.operation == operation
            && !self.ticket.is_empty()
            && self.target == target.digest()
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        target: &Target,
        operation: &str,
    ) -> sessions::Result<Value> {
        if !self.matches(target, operation) {
            return Err(denied());
        }
        let action = self.scope.action();
        Ok(match self.scope {
            Scope::SshTree
                if target
                    .ssh
                    .as_ref()
                    .is_some_and(|pin| pin.tree_directory.is_some()) =>
            {
                json!({"operationId":operation,"action":action,"view":super::tree::SUBTREE,
                    "subtreeMatches":self.same,"exitCode":0})
            }
            Scope::SshTree => {
                json!({"operationId":operation,"action":action,"treeMatches":self.same,"exitCode":0})
            }
            Scope::SshRevision => {
                json!({"operationId":operation,"action":action,"matches":self.same,"exitCode":0})
            }
            Scope::SftpVerify => {
                json!({"operationId":operation,"action":action,"matches":self.same})
            }
            _ => return Err(denied()),
        })
    }
}

pub(in crate::orchestration::worker_sessions) fn bound(
    review: &Review,
    operation: &str,
    value: &Projection,
) -> bool {
    let Projection::RemoteMatch(result) = value else {
        return !supported(review.access.scope);
    };
    result.scope == review.access.scope
        && review.token == result.ticket.as_str()
        && review.remote().is_ok_and(|remote| {
            result.matches(&remote.source.target, operation)
                && (result.scope != Scope::SshTree
                    || remote
                        .selection_grant
                        .as_ref()
                        .is_some_and(|grant| grant.belongs_to(Scope::SshTree, operation)))
        })
}

pub(in crate::orchestration::worker_sessions) fn projection(
    review: &Review,
    scope: Scope,
    same: bool,
) -> sessions::Result<Projection> {
    if !supported(scope)
        || review.access.scope != scope
        || review.remote().map_err(|_| denied())?.source.target.scope() != scope
    {
        return Err(denied());
    }
    let operation = super::reading_id(review)?;
    Ok(Projection::RemoteMatch(Comparison::capture(
        review, scope, operation, same,
    )))
}

pub(super) async fn complete(
    review: &Arc<Review>,
    scope: Scope,
    same: bool,
) -> super::Result<Projection> {
    let review = review.clone();
    tokio::task::spawn_blocking(move || projection(&review, scope, same))
        .await
        .map_err(|_| Failure::Revoked)?
        .map_err(|_| Failure::Revoked)
}

#[cfg(test)]
impl sessions::Operation {
    pub(in crate::orchestration::worker_sessions) fn altered_comparisons(&self) -> [Projection; 3] {
        let sample = || {
            Comparison::capture(
                &self.approval,
                self.approval.access.scope,
                self.id.clone(),
                true,
            )
        };
        fn substitute(id: &mut String) {
            let other = if id.starts_with('0') { "1" } else { "0" };
            id.replace_range(..1, other);
        }
        let mut ticket = sample();
        substitute(&mut ticket.ticket);
        let mut operation = sample();
        substitute(&mut operation.operation);
        let mut target = sample();
        substitute(&mut target.target);
        [ticket, operation, target].map(Projection::RemoteMatch)
    }

    // Inject a late or deliberately wrong-kind driver result to exercise
    // publication rejection independently of the transport checks.
    pub(in crate::orchestration::worker_sessions) fn sample_comparison(
        &self,
        scope: Scope,
        same: bool,
    ) -> Projection {
        Projection::RemoteMatch(Comparison::capture(
            &self.approval,
            scope,
            self.id.clone(),
            same,
        ))
    }
}
