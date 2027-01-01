//! A bounded observation is specific to the original catalog target,
//! approval and operation. The caller can request none of those anew.
use super::{Listing, MAX_SIZE, Scope, Target};
use crate::orchestration::worker_sessions::{self as sessions, Projection, Review, denied};
use serde_json::{Value, json};
use zeroize::Zeroizing;

pub(in crate::orchestration::worker_sessions) enum Observation {
    Size(u64),
    Matches(bool),
    Listing(Listing),
}

impl Observation {
    fn scope(&self) -> Scope {
        match self {
            Self::Size(_) => Scope::ObjectSize,
            Self::Matches(_) => Scope::ObjectVerify,
            Self::Listing(_) => Scope::ObjectList,
        }
    }
}

pub(in crate::orchestration::worker_sessions) struct Inspection {
    observation: Observation,
    operation: String,
    ticket: Zeroizing<String>,
    target: String,
}

impl Inspection {
    #[cfg(target_os = "linux")]
    pub(super) fn finish(
        review: &Review,
        operation: String,
        observation: Observation,
    ) -> Projection {
        Projection::ObjectInspection(Self {
            observation,
            operation,
            ticket: Zeroizing::new(review.token.clone()),
            target: review.resource.digest(),
        })
    }

    fn matches(&self, t: &Target, id: &str) -> bool {
        self.observation.scope() == t.scope()
            && !self.ticket.is_empty()
            && !id.is_empty()
            && self.operation == id
            && self.target == t.digest()
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        t: &Target,
        id: &str,
    ) -> sessions::Result<Value> {
        if !self.matches(t, id) {
            return Err(denied());
        }
        let pin = t
            .object
            .as_ref()
            .filter(|pin| pin.valid(t))
            .ok_or_else(denied)?;
        let action = t.scope().action();
        match &self.observation {
            Observation::Size(size) if *size <= MAX_SIZE => {
                Ok(json!({"operationId":id,"action":action,"bytes":size}))
            }
            Observation::Size(_) => Err(denied()),
            Observation::Matches(same) => {
                Ok(json!({"operationId":id,"action":action,"matches":same}))
            }
            Observation::Listing(list) => list.response(pin, id, action),
        }
    }
}

pub(in crate::orchestration::worker_sessions) fn bound(
    review: &Review,
    id: &str,
    projection: &Projection,
) -> bool {
    let scope = review.access.scope;
    match projection {
        Projection::ObjectInspection(output) => {
            scope == output.observation.scope()
                && review.token == output.ticket.as_str()
                && review
                    .remote()
                    .is_ok_and(|r| output.matches(&r.source.target, id))
        }
        _ => !matches!(
            scope,
            Scope::ObjectSize | Scope::ObjectVerify | Scope::ObjectList
        ),
    }
}

// Validate the same durable approval before opening a connection, using
// the credential, sending a request, accepting each page and publishing.
// The nested path grant remains mandatory in verify_bound_receipt.
#[cfg(target_os = "linux")]
pub(in crate::orchestration::worker_sessions) fn reading_id(
    review: &Review,
) -> Result<String, sessions::Failure> {
    use sessions::Failure::Revoked;
    if review.access.scope.command() != sessions::STORAGE {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, op.approval.as_ref()) || op.stop.is_cancelled() {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    if op.data.lock().map_err(|_| Revoked)?.is_some() {
        return Err(Revoked);
    }
    op.verify_bound_receipt(&store, false)
        .map_err(|_| Revoked)?;
    Ok(op.id.clone())
}

#[cfg(all(test, target_os = "linux"))]
impl sessions::Operation {
    pub(in crate::orchestration::worker_sessions) fn sample_storage(
        &self,
        observation: Observation,
    ) -> Projection {
        Inspection::finish(&self.approval, self.id.clone(), observation)
    }
}
