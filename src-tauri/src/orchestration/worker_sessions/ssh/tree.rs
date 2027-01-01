//! A tree is an immutable Git snapshot. A revision approval, a changed
//! login, or a worker-supplied path can never authorize this operation.
use super::{Pin, Projection, Review, Scope, SessionChannel, revision};
use crate::orchestration::worker_sessions::{self as sessions, OrchestrationService, denied};
use serde::{Deserialize, Deserializer};
use std::sync::Arc;

pub(in crate::orchestration::worker_sessions) const SUBTREE: &str = "gitSubtree";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Consent {
    confirmed: bool,
    tree_owner: String,
    target_ref: String,
    expected_tree: String,
    #[serde(default, deserialize_with = "super::pin::present")]
    tree_directory: Option<String>,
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
        || pin.tree_directory != c.tree_directory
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

pub(super) async fn compare(
    channel: SessionChannel,
    pin: &Pin,
    review: &Arc<Review>,
) -> super::Result<Projection> {
    let same = revision::compare_object(channel, pin, Scope::SshTree).await?;
    super::comparison::complete(review, Scope::SshTree, same).await
}
