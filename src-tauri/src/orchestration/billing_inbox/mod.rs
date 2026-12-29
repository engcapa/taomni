//! Local delivery channel for signed correction pages. No filenames,
//! invoice payloads or issuer credentials are accepted from the renderer.
use super::*;
use page::Page;
use source::Source;

pub(in crate::orchestration::billing_receipts) mod delivery;
mod page;
pub(in crate::orchestration) mod receive;
mod source;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Action {
    Sources {},
    Receive {
        source_ref: String,
        after: String,
        operation: receive::Operation,
    },
    Review {
        source_ref: String,
        after: String,
    },
    Apply {
        source_ref: String,
        after: String,
        review: String,
        confirmed: bool,
    },
}

fn fingerprint(
    prior: &Source,
    next: &Source,
    projection: &Projection,
    delivery: Option<&str>,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    if let Some(challenge) = delivery {
        hash.update(b"taomni.billing.inbox.deposit.v1\0");
        hash.update(challenge.as_bytes());
    } else {
        hash.update(b"taomni.billing.inbox.review.v1\0");
    }
    hash.update(prior.view().to_string());
    hash.update(next.view().to_string());
    hash.update(projection.fingerprint);
    hash.finalize().into()
}

enum Permit {
    Reviewing(String),
    Applying(Review),
}

impl Permit {
    fn begin(owner: &OrchestrationService, epoch: u64, action: &Action) -> Result<Self> {
        match action {
            Action::Review { .. } => {
                let id = Uuid::new_v4().to_string();
                // A slower file read may not resurrect an earlier review.
                *owner.billing_review.lock().map_err(|_| stale())? = Some(Review {
                    id: id.clone(),
                    epoch,
                    issued: now_ms(),
                    inbox: true,
                    fingerprint: [0; 32],
                });
                Ok(Self::Reviewing(id))
            }
            Action::Apply {
                review, confirmed, ..
            } => {
                let ticket = take_review(owner, review)?;
                if !confirmed || !ticket.inbox || ticket.fingerprint == [0; 32] {
                    return Err(stale());
                }
                ticket.check(epoch, now_ms())?;
                Ok(Self::Applying(ticket))
            }
            Action::Sources {} | Action::Receive { .. } => Err(invalid()),
        }
    }

    fn check(&self, owner: &OrchestrationService, epoch: u64) -> Result<()> {
        let now = now_ms();
        match self {
            Self::Applying(ticket) => ticket.check(epoch, now),
            Self::Reviewing(id) => {
                let slot = owner.billing_review.lock().map_err(|_| stale())?;
                let ticket = slot
                    .as_ref()
                    .filter(|t| t.id == *id && t.inbox && t.fingerprint == [0; 32])
                    .ok_or_else(stale)?;
                ticket.check(epoch, now)
            }
        }
    }

    fn finish(
        self,
        owner: &OrchestrationService,
        epoch: u64,
        store: &mut OrchestrationStore,
        prior: &Source,
        page: &Page,
        delivery: Option<&str>,
    ) -> Result<Value> {
        let now = now_ms();
        let next = page.next(prior);
        let generation = store.generation().to_owned();
        let projection = match &self {
            Self::Applying(_) => install(store, &page.statements, now, 1)?,
            Self::Reviewing(_) => preview(store, &page.statements, now, 1)?,
        };
        let digest = fingerprint(prior, &next, &projection, delivery);
        self.check(owner, epoch)?;
        let mut result = json!({"generation":generation,"before":prior.view(),"next":next.view(),"summary":projection.value});
        match self {
            Self::Reviewing(review) => {
                let mut slot = owner.billing_review.lock().map_err(|_| stale())?;
                let ticket = slot
                    .as_mut()
                    .filter(|t| t.id == review && t.inbox && t.fingerprint == [0; 32])
                    .ok_or_else(stale)?;
                ticket.fingerprint = digest;
                result["status"] = json!("review");
                result["review"] = json!(review);
                result["expiresAtMs"] = json!(ticket.issued + REVIEW_MS);
            }
            Self::Applying(ticket) => {
                if ticket.fingerprint != digest {
                    return Err(stale());
                }
                next.save(store, &page.raw, now)?;
                let receipt = json!({"sequence":next.sequence.to_string(),"headSha256":next.head});
                store.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main',?4,'confirmed',?2,?3)",
                    params![ticket.id,receipt.to_string(),now,if delivery.is_some() {"billing.delivery.v1"} else {"billing.inbox.v1"}]).map_err(|_|invalid())?;
                ticket.check(epoch, now_ms())?;
                result["status"] = json!("applied");
                result["review"] = json!(ticket.id);
            }
        }
        Ok(result)
    }
}

pub(super) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    generation: &str,
    action: &Action,
) -> Result<Value> {
    if let Action::Receive {
        source_ref,
        after,
        operation,
    } = action
    {
        return receive::execute(owner, epoch, generation, source_ref, after, operation);
    }
    let (source, permit) = {
        let store = owner.store_guard()?;
        let _access = owner.authority_guard(COMMAND, epoch)?;
        if store.generation() != generation {
            return Err(stale());
        }
        let (reference, after) = match action {
            Action::Receive { .. } => return Err(invalid()),
            Action::Sources {} => return source::catalog(&store, now_ms()),
            Action::Review { source_ref, after }
            | Action::Apply {
                source_ref, after, ..
            } => (source_ref, after),
        };
        let permit = Permit::begin(owner, epoch, action)?;
        let source = source::selected(&store, reference, after, now_ms())?;
        (source, permit)
    };

    // Never block the writer while opening a private source. On confirmation
    // the exact page is read and authenticated anew, then compared under CAS.
    let page = Page::read(owner.data_dir().ok_or_else(invalid)?, &source, now_ms())?;
    let result = owner.commit_admitted(COMMAND, epoch, |s| {
        if generation != s.generation()
            || source::selected(s, &source.reference, &source.head, now_ms())? != source
        {
            return Err(stale());
        }
        permit.check(owner, epoch)?;
        match page {
            Some(page) => permit.finish(owner, epoch, s, &source, &page, None),
            None if matches!(permit, Permit::Reviewing(_)) => {
                owner.billing_review.lock().map_err(|_| stale())?.take();
                Ok(json!({"status":"waiting","generation":generation,"before":source.view()}))
            }
            None => Err(stale()),
        }
    })?;
    let _access = owner.authority_guard(COMMAND, epoch)?;
    Ok(result)
}
