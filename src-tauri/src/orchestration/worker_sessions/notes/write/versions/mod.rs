//! A second, version-specific authorization on an original owner creation.
//! No task, note ID, title, arbitrary SQL or remote action is accepted.
use super::*;
use crate::notes::db::NoteItem;
#[path = "history.rs"]
mod predecessors;
pub(super) use predecessors::Projection;
mod ledger;
mod receipt;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    Update,
    Undo,
    Redo,
}

// A review remains bound to its exact wire contract through preview,
// dismissal and commit, even when two commands have the same shape.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edition {
    Single,
    History,
    Timeline,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Command {
    History {
        after: Option<String>,
    },
    Read {
        version_id: String,
        created_by: String,
        mode: Mode,
        confirmed: bool,
    },
    Preview {
        version_id: String,
        review: String,
        body: String,
    },
    PreviewRetained {
        version_id: String,
        created_by: String,
        review: String,
        selected: predecessors::Selection,
        confirmed: bool,
    },
    Commit {
        #[serde(default, deserialize_with = "predecessors::provided")]
        selected: Option<predecessors::Selection>,
        version_id: String,
        created_by: String,
        review: String,
        operation_id: String,
        mode: Mode,
        confirmed: bool,
        acknowledge_public: bool,
        acknowledge_history: bool,
        editor_idle: bool,
    },
    Dismiss {
        review: String,
    },
}

impl Command {
    pub fn starts(&self) -> bool {
        matches!(self, Self::History { .. } | Self::Read { .. })
    }
}

struct Pending {
    db: Database,
    base: receipt::Current,
    edition: Edition,
    mode: Mode,
    proposed: Option<Zeroizing<String>>,
    selected: Option<predecessors::Selection>,
    operation: String,
    review: String,
    epoch: u64,
    subscription: String,
    started: i64,
    until: Instant,
}

impl Pending {
    fn valid_time(&self) -> bool {
        Instant::now() < self.until && (self.started..self.started + TTL).contains(&now_ms())
    }
    fn live(&self, ctx: &Context<'_>) -> Result<()> {
        ctx.live()?;
        if ctx.epoch != self.epoch
            || ctx.subscription != self.subscription
            || !self.valid_time()
            || !(ctx.docked)()
        {
            return Err(denied());
        }
        self.db.current(ctx)
    }
    fn inspect(
        ctx: &Context<'_>,
        version: &str,
        created_by: &str,
        mode: Mode,
        edition: Edition,
    ) -> Result<Self> {
        if !(ctx.docked)() || !uuid(version) || !uuid(created_by) {
            return Err(denied());
        }
        let db = Database::open(ctx)?;
        let started = now_ms();
        let until = Instant::now() + Duration::from_millis(TTL as u64);
        let base = {
            let store = ctx.owner.store_guard()?;
            permit(&store, ctx.epoch, started)?;
            receipt::read(&db, &store, version, ctx.epoch, edition)?
        };
        if base.decision.created_by() != created_by {
            return Err(denied());
        }
        let proposed = match mode {
            Mode::Update => None,
            Mode::Undo => Some(Zeroizing::new(
                base.copies.previous().ok_or_else(denied)?.to_owned(),
            )),
            Mode::Redo => Some(Zeroizing::new(
                base.copies.following().ok_or_else(denied)?.to_owned(),
            )),
        };
        Ok(Self {
            db,
            base,
            edition,
            mode,
            proposed,
            selected: None,
            operation: Uuid::new_v4().to_string(),
            review: Uuid::new_v4().to_string(),
            epoch: ctx.epoch,
            subscription: ctx.subscription.to_owned(),
            started,
            until,
        })
    }
    fn preview(
        mut self,
        ctx: &Context<'_>,
        version: &str,
        body: Zeroizing<String>,
    ) -> Result<Self> {
        self.db.begin_check(ctx)?;
        self.live(ctx)?;
        if self.mode != Mode::Update
            || self.proposed.is_some()
            || self.base.decision.id() != version
            || self.base.note.body == body.as_str()
            || !source::writable(&self.base.note.title, &body, self.epoch)
        {
            return Err(denied());
        }
        let store = ctx.owner.store_guard()?;
        permit(&store, self.epoch, self.started)?;
        let current = receipt::read(&self.db, &store, version, self.epoch, self.edition)?;
        if current.decision.binding()? != self.base.decision.binding()?
            || current.copies.raw() != self.base.copies.raw()
        {
            return Err(denied());
        }
        self.proposed = Some(body);
        self.review = Uuid::new_v4().to_string();
        drop(store);
        Ok(self)
    }
    fn show(self, ctx: &Context<'_>, slot: &Slot) -> Result<Value> {
        self.live(ctx)?;
        let mut view = json!({
            "status":if self.proposed.is_none(){"source"}else{"review"},
            "versionId":self.base.decision.id(),"createdBy":self.base.decision.created_by(),
            "authorizedAtMs":self.base.decision.at(),"mode":self.mode,"review":self.review,
            "operationId":self.operation,"expiresAtMs":self.started+TTL,
            "noteId":self.base.note.id,"title":self.base.note.title,"before":self.base.note.body,
            "after":self.proposed.as_ref().map(|s|s.as_str()),"hasPrevious":self.base.copies.previous().is_some(),
            "tag":"agent-public"
        });
        if let Some(projection) = self.projection()? {
            view["retention"] = json!(projection);
        }
        if self.edition == Edition::Timeline {
            view["hasNext"] = json!(self.base.copies.following().is_some());
            if let Some(selected) = &self.selected {
                view["selected"] = json!(selected);
            }
        }
        let token = self.review.clone();
        let deadline = tokio::time::Instant::from_std(self.until);
        ctx.publish(|| {
            *slot.0.lock().map_err(|_| denied())? = Some(self);
            Ok(())
        })?;
        let weak = Arc::downgrade(ctx.owner);
        tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            if let Some(owner) = weak.upgrade()
                && let Ok(mut current) = owner.worker_sessions.note_owner.version.0.lock()
                && current.as_ref().is_some_and(|p| p.review == token)
            {
                *current = None;
            }
        });
        Ok(view)
    }

    fn commit(self, ctx: &Context<'_>) -> Result<Value> {
        let text = self.proposed.as_ref().ok_or_else(denied)?;
        self.db.begin_check(ctx)?;
        self.live(ctx)?;
        let tx = Transaction::new_unchecked(&self.db.conn, TransactionBehavior::Immediate)
            .map_err(|_| denied())?;
        self.live(ctx)?;
        {
            let store = ctx.owner.store_guard()?;
            permit(&store, self.epoch, self.started)?;
        }
        let grant = receipt::stage(ctx, &self, text)?;
        ctx.owner.commit_admitted(COMMAND, self.epoch, |store| {
            self.live(ctx)?;
            permit(store, self.epoch, self.started)?;
            grant.save(store)?;
            receipt::verify(&self, store, &grant, text)
        })?;
        // A durable authorization alone has no power to retry. Check the
        // original subscription, writer, windows, scope and version again.
        {
            let store = ctx.owner.store_guard()?;
            self.live(ctx)?;
            permit(&store, self.epoch, self.started)?;
            receipt::verify(&self, &store, &grant, text)?;
            ctx.publish(|| {
                if !self.valid_time() || !(ctx.docked)() {
                    return Err(denied());
                }
                self.db.current(ctx)?;
                tx.commit().map_err(|_| denied())
            })?;
            self.db.current(ctx)?;
            receipt::verify(&self, &store, &grant, text)?;
        }
        let status = match self.mode {
            Mode::Undo => "restored",
            Mode::Update => "updated",
            Mode::Redo => "redone",
        };
        let mut result = json!({"status":status,
            "mode":self.mode,"review":self.review,"operationId":self.operation,
            "versionId":self.base.decision.id(),"createdBy":self.base.decision.created_by(),
            "noteId":self.base.note.id,"authorizedAtMs":grant.at,"previousKept":matches!(self.mode, Mode::Update | Mode::Redo),
            "tag":"agent-public","localOnly":true,"deleted":false,"titleChanged":false});
        if let Some(projection) = self.projection()? {
            result["retention"] = json!(projection);
        }
        if self.edition == Edition::Timeline {
            result["nextKept"] = json!(self.mode == Mode::Undo);
            if let Some(selected) = &self.selected {
                result["selected"] = json!(selected);
            }
        }
        Ok(result)
    }
}

#[derive(Default)]
pub(super) struct Slot(Mutex<Option<Pending>>);

impl Slot {
    #[cfg(test)]
    pub(super) fn expire(&self) {
        self.0.lock().unwrap().as_mut().unwrap().until = Instant::now();
    }
    pub fn clear(&self) {
        if let Ok(mut current) = self.0.lock() {
            *current = None;
        }
    }
    fn take(&self, ctx: &Context<'_>, review: &str, edition: Edition) -> Result<Pending> {
        let mut locked = self.0.lock().map_err(|_| denied())?;
        if !locked.as_ref().is_some_and(|p| {
            p.edition == edition
                && p.review == review
                && p.subscription == ctx.subscription
                && p.epoch == ctx.epoch
        }) {
            return Err(denied());
        }
        locked.take().ok_or_else(denied)
    }
    pub fn execute(
        &self,
        ctx: &Context<'_>,
        command: Command,
        edition: Edition,
        reviewed: Option<Projection>,
        acknowledge_redo: Option<bool>,
    ) -> Result<Value> {
        let committing = matches!(&command, Command::Commit { .. });
        if (reviewed.is_some() && (edition == Edition::Single || !committing))
            || (acknowledge_redo.is_some() && (edition != Edition::Timeline || !committing))
            || (edition != Edition::Timeline
                && matches!(
                    &command,
                    Command::Read {
                        mode: Mode::Redo,
                        ..
                    } | Command::Commit {
                        mode: Mode::Redo,
                        ..
                    }
                ))
        {
            return Err(denied());
        }
        match command {
            Command::History { after } => {
                self.clear();
                ledger::history(ctx, after.as_deref(), edition)
            }
            Command::Read {
                version_id,
                created_by,
                mode,
                confirmed,
            } => {
                self.clear();
                if !confirmed {
                    return Err(denied());
                }
                Pending::inspect(ctx, &version_id, &created_by, mode, edition)?.show(ctx, self)
            }
            Command::Preview {
                version_id,
                review,
                body,
            } => self
                .take(ctx, &review, edition)?
                .preview(ctx, &version_id, Zeroizing::new(body))?
                .show(ctx, self),
            Command::PreviewRetained {
                version_id,
                created_by,
                review,
                selected,
                confirmed,
            } => {
                let pending = self.take(ctx, &review, edition)?;
                if !confirmed
                    || edition != Edition::Timeline
                    || pending.mode != Mode::Update
                    || pending.proposed.is_some()
                    || pending.base.decision.created_by() != created_by
                {
                    return Err(denied());
                }
                let body = pending.base.copies.selected(&selected)?;
                // Reuse the ordinary update path and re-read the complete
                // original receipt before releasing either public text.
                let mut preview = pending.preview(ctx, &version_id, body)?;
                preview.selected = Some(selected);
                preview.show(ctx, self)
            }
            Command::Dismiss { review } => {
                self.take(ctx, &review, edition)?;
                Ok(json!({"status":"dismissed","review":review}))
            }
            Command::Commit {
                selected,
                version_id,
                created_by,
                review,
                operation_id,
                mode,
                confirmed,
                acknowledge_public,
                acknowledge_history,
                editor_idle,
            } => {
                let current = self.take(ctx, &review, edition)?;
                if !confirmed
                    || !acknowledge_public
                    || !acknowledge_history
                    || (edition == Edition::Timeline && acknowledge_redo != Some(true))
                    || !editor_idle
                    || current.base.decision.id() != version_id
                    || current.base.decision.created_by() != created_by
                    || current.mode != mode
                    || current.operation != operation_id
                    || current.proposed.is_none()
                    || current.selected != selected
                    || current.projection()? != reviewed
                {
                    return Err(denied());
                }
                current.commit(ctx)
            }
        }
    }
}
