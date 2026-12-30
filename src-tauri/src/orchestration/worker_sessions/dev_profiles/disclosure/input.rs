//! Only this reader can reproduce the accepted name. All SQLite reads
//! use an independent read-only connection. The existing revision guard
//! reserves the original briefly across publication without editing rows.
use super::*;
use crate::runtime::sqlite_revision::SqliteRevision;
use std::{path::PathBuf, sync::OnceLock};

struct Receipt {
    operation: String,
    created: i64,
    expires: i64,
}

pub(in crate::orchestration::worker_sessions) struct Input {
    db: Mutex<Database>,
    observer: SqliteRevision,
    path: PathBuf,
    scope: String,
    grant: Grant,
    subscription: String,
    context: String,
    ticket: String,
    access: Access,
    salt: [u8; 16],
    proof: [u8; 32],
    started: Instant,
    opened: i64,
    expires: i64,
    receipt: OnceLock<Receipt>,
}

fn commitment(
    access: &Access,
    source: &Grant,
    entry: &Entry,
    ticket: &str,
    context: &str,
    salt: &[u8; 16],
) -> Result<[u8; 32]> {
    let data = Zeroizing::new(
        serde_json::to_vec(&(
            &access.generation,
            &access.run,
            &access.task,
            &access.dispatch,
            access.epoch,
            access.vault,
            &access.agent,
            access.deadline,
            source,
            entry,
            ticket,
            context,
        ))
        .map_err(|_| denied())?,
    );
    let mut hash = Sha256::new();
    hash.update(b"taomni.public-development-session.v1\0");
    hash.update(salt);
    hash.update(data.as_slice());
    Ok(hash.finalize().into())
}

impl Input {
    pub(super) fn capture(
        ctx: &Owner<'_>,
        access: Access,
        context: String,
        id: &str,
    ) -> Result<Self> {
        let db = Database::read_only(ctx)?;
        let path = ctx.service.data_dir().ok_or_else(denied)?.join("taomni.db");
        let observer = SqliteRevision::observe(&path).map_err(|_| denied())?;
        let (grant, entry) = ledger::read(ctx, &db, id)?;
        if access.scope != Scope::PublicProfile
            || db.never_opened(&grant)? != Some(true)
            || !eligible(&entry)
        {
            return Err(denied());
        }
        let started = Instant::now();
        let opened = now_ms();
        let expires = access.deadline.min(opened.saturating_add(TTL));
        let ticket = Uuid::new_v4().to_string();
        let salt = *Uuid::new_v4().as_bytes();
        let proof = commitment(&access, &grant, &entry, &ticket, &context, &salt)?;
        let input = Self {
            scope: db.scope.clone(),
            db: Mutex::new(db),
            observer,
            path,
            grant,
            subscription: ctx.subscription.into(),
            context,
            ticket,
            access,
            salt,
            proof,
            started,
            opened,
            expires,
            receipt: OnceLock::new(),
        };
        input.check()?;
        Ok(input)
    }

    fn live(&self) -> Result<()> {
        if self.started.elapsed().as_millis() >= TTL as u128
            || !(self.opened..self.expires).contains(&now_ms())
        {
            return Err(denied());
        }
        Ok(())
    }

    fn name(&self) -> Result<String> {
        self.live()?;
        let db = self.db.try_lock().map_err(|_| denied())?;
        db.restart_budget()?;
        db.observed(&self.access.generation)?;
        let entry = db.exact(&self.grant, self.access.vault)?;
        if !eligible(&entry)
            || db.never_opened(&self.grant)? != Some(true)
            || commitment(
                &self.access,
                &self.grant,
                &entry,
                &self.ticket,
                &self.context,
                &self.salt,
            )? != self.proof
        {
            return Err(denied());
        }
        db.observed(&self.access.generation)?;
        self.live()?;
        Ok(entry.name())
    }

    pub(super) fn preview(&self, ctx: &Owner<'_>) -> Result<Value> {
        let name = self.name()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        Ok(
            json!({"status":"review","review":self.ticket,"profileOperationId":self.grant.operation,
            "runId":self.access.run,"agentId":self.access.agent,"expiresAtMs":self.expires,"projection":projection(name)}),
        )
    }

    pub(super) fn review(self, ctx: &Owner<'_>) -> Arc<Review> {
        Arc::new(Review {
            gate: Mutex::default(),
            owner: Arc::downgrade(ctx.service),
            access: self.access.clone(),
            token: self.ticket.clone(),
            expires: self.expires,
            resource: Resource::PublicProfile(Box::new(self)),
        })
    }

    pub(super) fn same(&self, ctx: &Owner<'_>, request: &Request, token: &str) -> bool {
        self.ticket == token
            && self.context == request.context
            && self.subscription == ctx.subscription
            && self.access.task == request.task_id
            && Some(&self.access.dispatch) == request.dispatch_id.as_ref()
            && self.access.vault == ctx.vault
            && self.access.generation == ctx.service.generation()
    }

    pub(super) fn approve(&self, ctx: &Owner<'_>, id: &str, preview_digest: &str) -> Result<()> {
        let a = &self.access;
        let name = self.name()?;
        let visible = digest(&(
            "public-development-name-v1",
            &a.generation,
            &a.run,
            &a.task,
            &a.dispatch,
            &a.agent,
            &self.context,
            &self.ticket,
            &self.grant.operation,
            self.expires,
            name,
            "Browser",
            true,
            false,
        ))?;
        if self.grant.operation != id || self.receipt.get().is_some() || visible != preview_digest {
            return Err(denied());
        }
        self.check()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        ctx.live()
    }

    pub(in crate::orchestration::worker_sessions) fn check(&self) -> Result<()> {
        self.observer.check_current().map_err(|_| denied())?;
        self.name()?;
        self.observer.check_current().map_err(|_| denied())
    }

    pub(in crate::orchestration::worker_sessions) fn while_current<T>(
        &self,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.live()?;
        // The observer never issues DML. Its non-waiting reservation
        // prevents an editor commit between validation and delivery.
        let _guard = self.observer.lock_current().map_err(|_| denied())?;
        self.name()?;
        action()
    }

    pub(in crate::orchestration::worker_sessions) fn digest(&self) -> String {
        hex::encode(self.proof)
    }

    pub(in crate::orchestration::worker_sessions) fn opened(
        &self,
        s: &OrchestrationStore,
        id: &str,
        at: i64,
    ) -> Result<()> {
        self.live()?;
        let expires: i64 = s
            .conn
            .query_row(
                "SELECT expires_at FROM worker_session_receipts
             WHERE operation_id=?1 AND action=?2 AND target_digest=?3
             AND started_at=?4 AND state='reading'",
                rusqlite::params![id, PUBLIC_PROFILE, self.digest(), at],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !uuid(id) || expires > self.expires || expires <= at || at < self.opened {
            return Err(denied());
        }
        self.receipt
            .set(Receipt {
                operation: id.into(),
                created: at,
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
        self.live()?;
        if access != &self.access
            || access.scope != Scope::PublicProfile
            || owner.data_dir().ok_or_else(denied)?.join("taomni.db") != self.path
        {
            return Err(denied());
        }
        self.grant.require(s, &self.scope)?;
        let Some(receipt) = self.receipt.get() else {
            // A normal dashboard refresh after authorization may rotate its
            // subscription. Before authorization, the original is mandatory.
            return owner.with_owner_subscription(&self.subscription, || Ok(()));
        };
        let now = now_ms();
        if !(receipt.created..receipt.expires).contains(&now) {
            return Err(denied());
        }
        let exact:bool=s.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main'
                AND a.policy=?2 AND a.decision='confirmed' AND a.created_at=?3 AND a.result=r.state
                AND r.state IN ('reading','ready') AND r.generation=?4 AND r.task_id=?5
                AND r.dispatch_id=?6 AND r.epoch=?7 AND r.action=?8 AND r.target_digest=?9
                AND r.started_at=?3 AND r.expires_at=?10 AND r.updated_at>=?3
                AND r.updated_at<=?11 THEN 1 END)=1
             FROM audit_log a JOIN worker_session_receipts r USING(operation_id) WHERE a.operation_id=?1",
            rusqlite::params![receipt.operation,Scope::PublicProfile.policy(),receipt.created,access.generation,
                access.task,access.dispatch,access.epoch,PUBLIC_PROFILE,self.digest(),receipt.expires,now],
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
        result: &Projection,
    ) -> Result<Value> {
        let receipt = self.receipt.get().ok_or_else(denied)?;
        if receipt.operation != id
            || now_ms() >= receipt.expires
            || !matches!(result,Projection::PublicProfile(proof) if proof==&self.proof)
        {
            return Err(denied());
        }
        Ok(json!({"action":PUBLIC_PROFILE,"operationId":id,"profile":projection(self.name()?)}))
    }

    pub(super) fn read(&self, ticket: &str) -> Result<Projection> {
        // Review::check just reread the name under the shared reader gate.
        // Never contend with status or withdrawal by re-entering the
        // revision observer outside that gate. Publication rechecks again.
        self.live()?;
        if self.ticket != ticket || self.receipt.get().is_none() {
            return Err(denied());
        }
        Ok(Projection::PublicProfile(self.proof))
    }
}

fn projection(name: String) -> Value {
    json!({"name":name,"protocol":"Browser","developmentOnly":true,"hasCredentials":false})
}
