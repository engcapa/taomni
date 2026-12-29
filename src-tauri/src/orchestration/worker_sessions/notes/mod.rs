//! A real Core Notes connection belongs only to the reviewing desktop.
//! Keep the exact displayed projection in memory under a short-lived grant.
//! A commit anywhere in notes.db invalidates the result, including ABA.
use super::{
    Access, Failure, OrchestrationService, Projection, Resource, Result, Review, Scope, denied,
};
use crate::runtime::sqlite_revision::SqliteRevision;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

mod source;
#[cfg(target_os = "linux")]
pub(crate) mod write;

pub(super) struct Input {
    profile: source::Profile,
    db: SqliteRevision,
    selected: source::Selected,
    digest: [u8; 32],
    pub scope: Scope,
}

impl Input {
    pub(super) fn capture(
        owner: &OrchestrationService,
        access: &Access,
        query: String,
    ) -> Result<Self> {
        let query = Zeroizing::new(query);
        if !cfg!(target_os = "linux") || !access.scope.notes() {
            return Err(denied());
        }
        let profile = source::Profile::open(owner.data_dir().ok_or_else(denied)?)?;
        let db = SqliteRevision::observe(&profile.path).map_err(|_| denied())?;
        profile.check()?;
        let selected = db
            .read(|conn| {
                source::select(conn, access.scope, &query, access.vault)
                    .map_err(|_| "unavailable".to_owned())
            })
            .map_err(|_| denied())?;
        let mut hash = Sha256::new();
        hash.update(b"taomni.worker.notes.v1\0");
        // A private per-review salt prevents guessing short titles from
        // the durable receipt. Only the operation identity is public.
        hash.update(Uuid::new_v4().as_bytes());
        hash.update(access.dispatch.as_bytes());
        hash.update(access.scope.action().as_bytes());
        selected.bind(&mut hash);
        let result = Self {
            profile,
            db,
            selected,
            scope: access.scope,
            digest: hash.finalize().into(),
        };
        result.check()?;
        Ok(result)
    }

    pub(super) fn check(&self) -> Result<()> {
        self.profile.check()?;
        self.db.check_current().map_err(|_| denied())
    }

    pub(super) fn while_current<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        self.profile.check()?;
        let _publication = self.db.lock_current().map_err(|_| denied())?;
        self.profile.check()?;
        action()
    }

    pub(super) fn digest(&self) -> String {
        hex::encode(self.digest)
    }

    pub(super) fn preview(&self) -> Value {
        let mut view = self.selected.output();
        view["action"] = json!(self.scope.action());
        view
    }

    pub(super) fn response(&self, id: &str, projection: &Projection) -> Result<Value> {
        if !matches!(projection,Projection::Notes(digest) if *digest==self.digest) {
            return Err(denied());
        }
        let mut value = self.preview();
        value["operationId"] = json!(id);
        Ok(value)
    }
}

pub(super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    tokio::task::spawn_blocking(move || {
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        review.check().map_err(|_| Failure::Revoked)?;
        let Resource::Notes(input) = &review.resource else {
            return Err(Failure::Revoked);
        };
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        Ok(Projection::Notes(input.digest))
    })
    .await
    .map_err(|_| Failure::Failed)?
}
