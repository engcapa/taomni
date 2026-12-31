//! The desktop sees the complete projection before consent. Only a salted
//! commitment is durable. The active operation must still match the original
//! lease, source and unique authorization at publication and consumption.
use super::*;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

struct Receipt {
    operation: String,
    created: i64,
    expires: i64,
}

pub(in crate::orchestration::worker_sessions) struct Input {
    original: Arc<Pending>,
    salt: [u8; 16],
    digest: [u8; 32],
    receipt: OnceLock<Receipt>,
}

fn commitment(p: &Pending, salt: &[u8; 16], view: &Rectangle) -> Result<[u8; 32]> {
    let a = &p.access;
    let file = p.selection.get().ok_or_else(denied)?;
    let target = p.offer.get().ok_or_else(denied)?;
    let bytes = Zeroizing::new(
        serde_json::to_vec(&(
            &a.generation,
            &a.run,
            &a.task,
            &a.dispatch,
            a.epoch,
            a.vault,
            &a.agent,
            &p.id,
            &target.id,
            file.details(),
            &view.sheet,
            &view.range,
            &view.cells,
        ))
        .map_err(|_| denied())?,
    );
    let mut hash = Sha256::new();
    hash.update(b"taomni.public-workbook.v1\0");
    hash.update(salt);
    hash.update(bytes.as_slice());
    Ok(hash.finalize().into())
}

impl Input {
    pub(super) fn new(original: Arc<Pending>) -> Result<Self> {
        let salt = *Uuid::new_v4().as_bytes();
        let target = original
            .offer
            .get()
            .filter(|o| o.live())
            .ok_or_else(denied)?;
        let digest = match (&target.projection, original.access.scope) {
            (Preview::Single(rectangle), Scope::Workbook) => {
                commitment(&original, &salt, rectangle)?
            }
            (Preview::WordTable(proof), Scope::WordTable) => proof.commitment(&original, &salt)?,
            (Preview::ArchiveMembers(proof), Scope::ArchiveMembers) => {
                proof.commitment(&original, &salt)?
            }
            (Preview::Compared(compared), Scope::WorkbookDifferences) => {
                compared.commitment(&original, &salt)?
            }
            _ => return Err(denied()),
        };
        Ok(Self {
            original,
            salt,
            digest,
            receipt: OnceLock::new(),
        })
    }
    fn file(&self) -> Result<&PublicFile> {
        self.original.selection.get().ok_or_else(denied)
    }
    fn offer(&self) -> Result<&Offer> {
        self.original.offer.get().ok_or_else(denied)
    }
    pub(in crate::orchestration::worker_sessions) fn subscriber(&self) -> &str {
        &self.original.subscription
    }
    pub(in crate::orchestration::worker_sessions) fn scope(&self) -> Scope {
        self.original.access.scope
    }
    pub(in crate::orchestration::worker_sessions) fn deadline(&self) -> i64 {
        if matches!(
            self.scope(),
            Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
        ) {
            return self
                .offer()
                .map_or(0, |offer| offer.expires.min(self.original.expires));
        }
        self.original.expires
    }
    pub(in crate::orchestration::worker_sessions) fn digest(&self) -> String {
        hex::encode(self.digest)
    }
    pub(in crate::orchestration::worker_sessions) fn check(&self) -> Result<()> {
        if !self.original.live()
            || (matches!(
                self.scope(),
                Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
            ) && !self.offer()?.live())
        {
            return Err(denied());
        }
        if self.scope() == Scope::ArchiveMembers {
            return self.original.archive.get().ok_or_else(denied)?.unchanged();
        }
        self.file()?.unchanged()
    }
    pub(in crate::orchestration::worker_sessions) fn while_current<T>(
        &self,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        // The bounded reread precedes the writer. verify() and response()
        // also compare metadata and file identity during the short commit.
        self.check()?;
        if self.scope() == Scope::ArchiveMembers {
            self.original
                .archive
                .get()
                .ok_or_else(denied)?
                .recheck(&|| self.original.live())?;
        } else {
            self.file()?.recheck(&|| self.original.live())?;
        }
        action()
    }
    pub(in crate::orchestration::worker_sessions) fn opened(
        &self,
        s: &OrchestrationStore,
        id: &str,
        now: i64,
    ) -> Result<()> {
        let expires: i64 = s
            .conn
            .query_row(
                "SELECT expires_at FROM worker_session_receipts WHERE operation_id=?1 AND action=?2
                 AND target_digest=?3 AND started_at=?4 AND state='reading'",
                rusqlite::params![id, self.scope().action(), self.digest(), now],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        if expires > self.deadline() || expires <= now || !self.offer()?.live() {
            return Err(denied());
        }
        self.receipt
            .set(Receipt {
                operation: id.into(),
                created: now,
                expires,
            })
            .map_err(|_| denied())
    }
    pub(in crate::orchestration::worker_sessions) fn verify(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        access: &Access,
    ) -> Result<()> {
        self.check()?;
        let p = &self.original;
        if access != &p.access
            || !matches!(
                access.scope,
                Scope::Workbook
                    | Scope::WorkbookDifferences
                    | Scope::WordTable
                    | Scope::ArchiveMembers
            )
        {
            return Err(denied());
        }
        let Some(receipt) = self.receipt.get() else {
            // Before the first receipt is emitted, a changed subscriber
            // cannot authorize the selection. A receipt may itself trigger a
            // normal refresh. It does not transfer the Worker's lease.
            if !self.offer()?.live() {
                return Err(denied());
            }
            return owner.with_owner_subscription(&p.subscription, || Ok(()));
        };
        if matches!(access.scope, Scope::WordTable | Scope::ArchiveMembers) {
            owner.with_owner_subscription(&p.subscription, || Ok(()))?;
        }
        if !(receipt.created..receipt.expires).contains(&now_ms()) {
            return Err(denied());
        }
        let exact:bool=s.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main' AND a.policy=?2
                AND a.decision='confirmed' AND a.created_at=?3 AND a.result=r.state
                AND r.state IN ('reading','ready') AND r.generation=?4 AND r.task_id=?5
                AND r.dispatch_id=?6 AND r.epoch=?7 AND r.action=?8 AND r.target_digest=?9
                AND r.started_at=?3 AND r.expires_at=?10 AND r.updated_at>=?3
                AND r.updated_at<=?11 THEN 1 END)=1
             FROM audit_log a JOIN worker_session_receipts r USING(operation_id) WHERE a.operation_id=?1",
            rusqlite::params![receipt.operation,access.scope.policy(),receipt.created,access.generation,
            access.task,access.dispatch,access.epoch,access.scope.action(),self.digest(),receipt.expires,now_ms()],
            |row|row.get(0)
        ).map_err(|_|denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }
    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        id: &str,
        projection: &Projection,
    ) -> Result<Value> {
        self.check()?;
        let receipt = self.receipt.get().ok_or_else(denied)?;
        if receipt.operation != id || now_ms() >= receipt.expires {
            return Err(denied());
        }
        match (&self.offer()?.projection, self.scope(), projection) {
            (
                Preview::ArchiveMembers(proof),
                Scope::ArchiveMembers,
                Projection::ArchiveMembers(hash),
            ) if hash == &self.digest
                && proof.commitment(&self.original, &self.salt)? == self.digest =>
            {
                proof.response(&self.original, id)
            }
            (Preview::WordTable(proof), Scope::WordTable, Projection::WordTable(cells))
                if proof.commitment(&self.original, &self.salt)? == self.digest =>
            {
                proof.response(&self.original, id, cells)
            }
            (Preview::Single(view), Scope::Workbook, Projection::Workbook(hash))
                if hash == &self.digest
                    && commitment(&self.original, &self.salt, view)? == self.digest =>
            {
                Ok(json!({"operationId":id,"action":CELLS,"range":view.range,"cells":view.cells}))
            }
            (
                Preview::Compared(compared),
                Scope::WorkbookDifferences,
                Projection::WorkbookDifferences(hash),
            ) if hash == &self.digest
                && compared.commitment(&self.original, &self.salt)? == self.digest =>
            {
                Ok(compared.response(id))
            }
            _ => Err(denied()),
        }
    }

    fn project(&self, offer: &Offer, live: &dyn Fn() -> bool) -> Result<Projection> {
        match (&offer.projection, self.scope()) {
            (Preview::ArchiveMembers(proof), Scope::ArchiveMembers) => {
                proof.verify(&self.original, live)?;
                if proof.commitment(&self.original, &self.salt)? != self.digest {
                    return Err(denied());
                }
                Ok(Projection::ArchiveMembers(self.digest))
            }
            (Preview::WordTable(proof), Scope::WordTable) => {
                let observed = proof.read(&self.original, live)?;
                if proof.commitment(&self.original, &self.salt)? != self.digest {
                    return Err(denied());
                }
                Ok(Projection::WordTable(observed))
            }
            (Preview::Single(view), Scope::Workbook) => {
                let checked = self
                    .file()?
                    .project(view.sheet.index, view.range.clone(), live)?;
                let observed = commitment(&self.original, &self.salt, &checked)?;
                if observed != self.digest {
                    return Err(denied());
                }
                Ok(Projection::Workbook(observed))
            }
            (Preview::Compared(value), Scope::WorkbookDifferences) => {
                value.reproject(&self.original, live)?;
                let observed = value.commitment(&self.original, &self.salt)?;
                if observed != self.digest {
                    return Err(denied());
                }
                Ok(Projection::WorkbookDifferences(observed))
            }
            _ => Err(denied()),
        }
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    tokio::task::spawn_blocking(move || {
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        review.check().map_err(|_| Failure::Revoked)?;
        let Resource::Workbook(input) = &review.resource else {
            return Err(Failure::Revoked);
        };
        let offer = input.offer().map_err(|_| Failure::Revoked)?;
        if offer.id != review.token {
            return Err(Failure::Revoked);
        }
        let live = || {
            !stop.is_cancelled()
                && input.original.live()
                && (!matches!(
                    input.scope(),
                    Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
                ) || offer.live())
        };
        let checked = input.project(offer, &live).map_err(|_| {
            if stop.is_cancelled() {
                Failure::Cancelled
            } else {
                Failure::Revoked
            }
        })?;
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        review.check().map_err(|_| Failure::Revoked)?;
        Ok(checked)
    })
    .await
    .map_err(|_| Failure::Failed)?
}
