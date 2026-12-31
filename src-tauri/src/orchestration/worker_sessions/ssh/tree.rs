//! A tree is an immutable Git snapshot. A revision approval, a changed
//! login, or a worker-supplied path can never authorize this operation.
use super::{Failure, Pin, Projection, Review, Scope, SessionChannel, revision};
use crate::orchestration::worker_sessions::{
    self as sessions, OrchestrationService, catalog::Target, denied,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Consent {
    confirmed: bool,
    tree_owner: String,
    target_ref: String,
    expected_tree: String,
    root: String,
    host_key_sha256: String,
}

pub(in crate::orchestration::worker_sessions) fn consent<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(in crate::orchestration::worker_sessions) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    consent: Option<&Consent>,
) -> sessions::Result<Option<String>> {
    if review.access.scope != Scope::SshTree {
        return if consent.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let c = consent.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let pin = target
        .ssh
        .as_ref()
        .filter(|p| p.valid(target.engine))
        .ok_or_else(denied)?;
    let reference = target.digest();
    if !c.confirmed
        || target.scope() != Scope::SshTree
        || c.target_ref != reference
        || pin.expected_tree.as_ref() != Some(&c.expected_tree)
        || pin.root != c.root
        || pin.host_key_sha256 != c.host_key_sha256
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::SshTree,
        &c.tree_owner,
    )?;
    Ok(Some(reference))
}

pub(in crate::orchestration::worker_sessions) struct Comparison {
    ticket: Zeroizing<String>,
    operation: String,
    target: String,
    same: bool,
}

impl Comparison {
    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        target: &Target,
        operation: &str,
    ) -> sessions::Result<Value> {
        if target.scope() != Scope::SshTree
            || self.operation != operation
            || self.target != target.digest()
            || self.ticket.is_empty()
        {
            return Err(denied());
        }
        Ok(
            json!({"operationId":operation,"action":sessions::SSH_TREE,"treeMatches":self.same,"exitCode":0}),
        )
    }
}

pub(in crate::orchestration::worker_sessions) fn bound(
    review: &Review,
    value: &Projection,
) -> bool {
    match value {
        Projection::TreeMatch(v) => {
            review.access.scope == Scope::SshTree
                && review.token == v.ticket.as_str()
                && review.remote().is_ok_and(|r| {
                    r.source.target.digest() == v.target
                        && r.selection_grant
                            .as_ref()
                            .is_some_and(|g| g.belongs_to(Scope::SshTree, &v.operation))
                })
        }
        _ => review.access.scope != Scope::SshTree,
    }
}

pub(in crate::orchestration::worker_sessions) fn projection(
    review: &Review,
    same: bool,
) -> sessions::Result<Projection> {
    if review.access.scope != Scope::SshTree {
        return Err(denied());
    }
    Ok(Projection::TreeMatch(Comparison {
        ticket: Zeroizing::new(review.token.clone()),
        operation: super::reading_id(review)?,
        target: review
            .remote()
            .map_err(|_| denied())?
            .source
            .target
            .digest(),
        same,
    }))
}

pub(super) async fn compare(
    channel: SessionChannel,
    pin: &Pin,
    review: &Arc<Review>,
) -> super::Result<Projection> {
    let same = revision::compare_object(channel, pin, Scope::SshTree).await?;
    let review = review.clone();
    tokio::task::spawn_blocking(move || projection(&review, same))
        .await
        .map_err(|_| Failure::Revoked)?
        .map_err(|_| Failure::Revoked)
}
