//! Only this reader can reproduce the accepted name. All SQLite reads
//! use an independent read-only connection. The existing revision guard
//! reserves the original briefly across publication without editing rows.
use super::*;
use crate::runtime::sqlite_revision::SqliteRevision;
use std::{path::PathBuf, sync::OnceLock};

#[path = "directory.rs"]
mod directory;
use directory::Directory;
pub(super) use directory::{DirectoryChoice, Target, add_progress};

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
    grants: Vec<Grant>,
    subscription: String,
    context: String,
    ticket: String,
    access: Access,
    salt: [u8; 16],
    proof: [u8; 32],
    directory: Option<Directory>,
    started: Instant,
    opened: i64,
    expires: i64,
    receipt: OnceLock<Receipt>,
}

pub(super) fn commitment(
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
        ids: &[String],
        targets: Option<&[Target]>,
    ) -> Result<Self> {
        if !group::valid_ids(access.scope, ids) {
            return Err(denied());
        }
        let db = Database::read_only(ctx)?;
        let path = ctx.service.data_dir().ok_or_else(denied)?.join("taomni.db");
        let observer = SqliteRevision::observe(&path).map_err(|_| denied())?;
        let mut grants = Vec::with_capacity(ids.len());
        let mut entries = Vec::with_capacity(ids.len());
        for id in ids {
            let (grant, entry) = ledger::read(ctx, &db, id)?;
            if db.never_opened(&grant)? != Some(true) {
                return Err(denied());
            }
            grants.push(grant);
            entries.push(entry);
        }
        let started = Instant::now();
        let opened = now_ms();
        let expires = access.deadline.min(opened.saturating_add(TTL));
        let ticket = Uuid::new_v4().to_string();
        let salt = *Uuid::new_v4().as_bytes();
        let proof = group::proof(&db, &access, &grants, &entries, &ticket, &context, &salt)?;
        let (directory, proof) = match (access.scope, targets) {
            (Scope::PublicDirectory, Some(targets)) => {
                let directory = Directory::new(&grants, targets)?;
                let bound = directory.bind(proof)?;
                (Some(directory), bound)
            }
            (Scope::PublicDirectory, _) | (_, Some(_)) => return Err(denied()),
            _ => (None, proof),
        };
        let input = Self {
            directory,
            scope: db.scope.clone(),
            db: Mutex::new(db),
            observer,
            path,
            grants,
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

    pub(in crate::orchestration::worker_sessions) fn scope(&self) -> Scope {
        self.access.scope
    }
    pub(in crate::orchestration::worker_sessions) fn subscriber(&self) -> &str {
        &self.subscription
    }
    fn names(&self) -> Result<Vec<String>> {
        self.live()?;
        let db = self.db.try_lock().map_err(|_| denied())?;
        db.restart_budget()?;
        db.observed(&self.access.generation)?;
        let mut entries = Vec::with_capacity(self.grants.len());
        for grant in &self.grants {
            let entry = db.exact(grant, self.access.vault)?;
            if db.never_opened(grant)? != Some(true) {
                return Err(denied());
            }
            entries.push(entry);
        }
        let proof = group::proof(
            &db,
            &self.access,
            &self.grants,
            &entries,
            &self.ticket,
            &self.context,
            &self.salt,
        )?;
        let proof = match (&self.directory, self.access.scope) {
            (Some(directory), Scope::PublicDirectory) => directory.bind(proof)?,
            (None, Scope::PublicProfile | Scope::PublicProfiles) => proof,
            _ => return Err(denied()),
        };
        if proof != self.proof {
            return Err(denied());
        }
        db.observed(&self.access.generation)?;
        self.live()?;
        Ok(entries.iter().map(Entry::name).collect())
    }

    pub(super) fn preview(&self, ctx: &Owner<'_>) -> Result<Value> {
        let names = self.names()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        let mut response = json!({"status":"review","review":self.ticket,
            "runId":self.access.run,"agentId":self.access.agent,"expiresAtMs":self.expires});
        if let Some(directory) = &self.directory {
            response["profiles"] = directory.preview(&self.grants, names)?;
        } else if self.access.scope == Scope::PublicProfiles {
            let rows = self
                .grants
                .iter()
                .zip(names)
                .map(|(source, name)| {
                    let mut row = projection(name);
                    row["profileOperationId"] = json!(source.operation);
                    row
                })
                .collect::<Vec<_>>();
            response["profiles"] = Value::Array(rows);
        } else {
            let [grant] = self.grants.as_slice() else {
                return Err(denied());
            };
            response["profileOperationId"] = json!(grant.operation);
            response["projection"] = projection(names.into_iter().next().ok_or_else(denied)?);
        }
        Ok(response)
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
        if a.scope != Scope::PublicProfile {
            return Err(denied());
        }
        let [grant] = self.grants.as_slice() else {
            return Err(denied());
        };
        let name = self.names()?.into_iter().next().ok_or_else(denied)?;
        let visible = digest(&(
            "public-development-name-v1",
            &a.generation,
            &a.run,
            &a.task,
            &a.dispatch,
            &a.agent,
            &self.context,
            &self.ticket,
            &grant.operation,
            self.expires,
            name,
            "Browser",
            true,
            false,
        ))?;
        if grant.operation != id || self.receipt.get().is_some() || visible != preview_digest {
            return Err(denied());
        }
        self.check()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        ctx.live()
    }

    pub(super) fn approve_names(
        &self,
        ctx: &Owner<'_>,
        approved: &[group::Choice],
        preview_digest: &str,
    ) -> Result<()> {
        if self.access.scope != Scope::PublicProfiles
            || self.receipt.get().is_some()
            || self.grants.len() != approved.len()
            || self.grants.iter().zip(approved).any(|(grant, row)| {
                !row.public_name_only || grant.operation != row.profile_operation_id
            })
        {
            return Err(denied());
        }
        let names = self.names()?;
        if group::visible(
            &self.access,
            &self.context,
            &self.ticket,
            self.expires,
            &self.grants,
            &names,
        )? != preview_digest
        {
            return Err(denied());
        }
        self.check()?;
        self.db.try_lock().map_err(|_| denied())?.current(ctx)?;
        ctx.live()
    }

    pub(in crate::orchestration::worker_sessions) fn check(&self) -> Result<()> {
        self.observer.check_current().map_err(|_| denied())?;
        drop(self.names()?);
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
        drop(self.names()?);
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
                rusqlite::params![id, self.access.scope.action(), self.digest(), at],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !uuid(id) || expires > self.expires || expires <= at || at < self.opened {
            return Err(denied());
        }
        if let Some(directory) = &self.directory {
            directory.opened(s, id)?;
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
        self.verify_with_state(owner, s, access, false)
    }

    pub(in crate::orchestration::worker_sessions) fn verify_with_state(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        access: &Access,
        consumed: bool,
    ) -> Result<()> {
        self.live()?;
        if (consumed && self.directory.is_none())
            || access != &self.access
            || !matches!(
                access.scope,
                Scope::PublicProfile | Scope::PublicProfiles | Scope::PublicDirectory
            )
            || owner.data_dir().ok_or_else(denied)?.join("taomni.db") != self.path
        {
            return Err(denied());
        }
        for source in &self.grants {
            source.require(s, &self.scope)?;
        }
        let Some(receipt) = self.receipt.get() else {
            if consumed {
                return Err(denied());
            }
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
                AND CASE WHEN ?12 THEN r.state='consumed' ELSE r.state IN ('reading','ready') END
                AND r.generation=?4 AND r.task_id=?5
                AND r.dispatch_id=?6 AND r.epoch=?7 AND r.action=?8 AND r.target_digest=?9
                AND r.started_at=?3 AND r.expires_at=?10 AND r.updated_at>=?3
                AND r.updated_at<=?11 THEN 1 END)=1
             FROM audit_log a JOIN worker_session_receipts r USING(operation_id) WHERE a.operation_id=?1",
            rusqlite::params![receipt.operation,access.scope.policy(),receipt.created,access.generation,
                access.task,access.dispatch,access.epoch,access.scope.action(),self.digest(),receipt.expires,now,consumed],
            |row|row.get(0)
        ).map_err(|_|denied())?;
        if let Some(directory) = &self.directory {
            owner.with_owner_subscription(&self.subscription, || Ok(()))?;
            directory.verify_journal(s, receipt, consumed)?;
        }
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
        if receipt.operation != id || now_ms() >= receipt.expires {
            return Err(denied());
        }
        match (self.access.scope, result) {
            // Publication checks only the sealed result. A generic session.get
            // can never materialize a directory row or a category.
            (Scope::PublicDirectory, Projection::PublicDirectory(proof))
                if proof == &self.proof && self.directory.is_some() =>
            {
                Ok(json!({"action":PUBLIC_DIRECTORY,"operationId":id}))
            }
            (Scope::PublicProfile, Projection::PublicProfile(proof)) if proof == &self.proof => {
                let name = self.names()?.into_iter().next().ok_or_else(denied)?;
                Ok(json!({"action":PUBLIC_PROFILE,"operationId":id,"profile":projection(name)}))
            }
            (Scope::PublicProfiles, Projection::PublicProfiles(proof)) if proof == &self.proof => {
                let profiles = self
                    .names()?
                    .into_iter()
                    .map(projection)
                    .collect::<Vec<_>>();
                Ok(json!({"action":PUBLIC_PROFILES,"operationId":id,"profiles":profiles}))
            }
            _ => Err(denied()),
        }
    }

    pub(super) fn read(&self, ticket: &str) -> Result<Projection> {
        // Review::check just reread the name under the shared reader gate.
        // Never contend with status or withdrawal by re-entering the
        // revision observer outside that gate. Publication rechecks again.
        self.live()?;
        if self.ticket != ticket || self.receipt.get().is_none() {
            return Err(denied());
        }
        match self.access.scope {
            Scope::PublicProfile => Ok(Projection::PublicProfile(self.proof)),
            Scope::PublicProfiles => Ok(Projection::PublicProfiles(self.proof)),
            Scope::PublicDirectory => Ok(Projection::PublicDirectory(self.proof)),
            _ => Err(denied()),
        }
    }
}

fn projection(name: String) -> Value {
    json!({"name":name,"protocol":"Browser","developmentOnly":true,"hasCredentials":false})
}
