//! Only the main subscriber that opened this chooser may make the
//! decision. A dismissed or late picker cannot replace a new review.
use super::*;
use crate::orchestration::local_workbook::public_archive::PublicArchive;
use std::collections::VecDeque;
mod inventory;

const SELECT: Duration = Duration::from_secs(120);
const PREVIEW: Duration = Duration::from_secs(60);

pub(super) enum Preview {
    Single(Rectangle),
    Compared(differences::Comparison),
    WordTable(word::Approval),
    ArchiveMembers(archive::Approval),
}

pub(super) struct Offer {
    pub id: String,
    pub projection: Preview,
    pub expires: i64,
    pub until: Instant,
}
impl Offer {
    pub(super) fn live(&self) -> bool {
        self.expires > now_ms() && self.until > Instant::now()
    }
}

pub(super) struct Pending {
    pub gate: Mutex<()>,
    pub access: Access,
    pub selection: OnceLock<PublicFile>,
    pub archive: OnceLock<PublicArchive>,
    pub offer: OnceLock<Offer>,
    pub id: String,
    pub subscription: String,
    pub expires: i64,
    start: i64,
    limit: Instant,
    renderer: Renderer,
    cancel: CancellationToken,
    context: String,
}

#[derive(Default)]
struct State {
    item: Option<Arc<Pending>>,
    closed: VecDeque<(String, String)>,
}
impl State {
    fn remember(&mut self, sub: &str, context: &str) {
        if self.closed.iter().any(|(s, c)| s == sub && c == context) {
            return;
        }
        if self.closed.len() == 128 {
            self.closed.pop_front();
        }
        self.closed.push_back((sub.into(), context.into()));
    }
    fn retire(&mut self, stop: bool) {
        if let Some(p) = self.item.take() {
            self.remember(&p.subscription, &p.context);
            if stop {
                p.cancel.cancel();
            }
        }
    }
}

#[derive(Default)]
pub(in crate::orchestration::worker_sessions) struct Slot {
    state: Mutex<State>,
    pub(super) picker: Mutex<()>,
}

impl Slot {
    pub(in crate::orchestration::worker_sessions) fn revoke(&self) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retire(true);
    }
    fn register(&self, offer: &Arc<Pending>) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| denied())?;
        if state
            .closed
            .iter()
            .any(|(s, c)| s == &offer.subscription && c == &offer.context)
            || state
                .item
                .as_ref()
                .is_some_and(|p| p.context == offer.context && p.subscription == offer.subscription)
        {
            return Err(denied());
        }
        state.retire(true);
        state.item = Some(offer.clone());
        Ok(())
    }
    pub(super) fn dismiss(
        &self,
        scope: Scope,
        sub: &str,
        context: &str,
        task: &str,
        dispatch: &str,
        id: Option<&str>,
    ) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.item.as_ref().is_some_and(|p| {
            p.access.scope == scope
                && p.context == context
                && p.subscription == sub
                && p.access.task == task
                && p.access.dispatch == dispatch
                && id.is_none_or(|v| v == p.id)
        }) {
            state.retire(true);
        } else if id.is_none() {
            state.remember(sub, context);
        }
    }
    pub(super) fn withdraw(&self, p: &Arc<Pending>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.item.as_ref().is_some_and(|v| Arc::ptr_eq(p, v)) {
            state.retire(true);
        }
    }
    pub(super) fn find(
        &self,
        access: &Access,
        sub: &str,
        context: &str,
        id: &str,
    ) -> Result<Arc<Pending>> {
        let item = self
            .state
            .lock()
            .map_err(|_| denied())?
            .item
            .clone()
            .ok_or_else(denied)?;
        if item.context != context || item.subscription != sub || item.id != id || !item.live() {
            return Err(denied());
        }
        item.access.verify_current(access.clone())?;
        Ok(item)
    }
}

impl Pending {
    pub(super) fn issue(
        owner: &Arc<OrchestrationService>,
        access: Access,
        renderer: Renderer,
        subscription: String,
        context: String,
    ) -> Result<Arc<Self>> {
        let start = now_ms();
        let pending = Arc::new(Self {
            expires: access.deadline.min(start + SELECT.as_millis() as i64),
            start,
            limit: Instant::now() + SELECT,
            access,
            subscription,
            context,
            renderer,
            id: fresh(),
            gate: Mutex::new(()),
            cancel: CancellationToken::new(),
            selection: OnceLock::new(),
            archive: OnceLock::new(),
            offer: OnceLock::new(),
        });
        if owner
            .worker_sessions
            .find(&pending.access.dispatch)?
            .is_some()
        {
            return Err(denied());
        }
        let _auth = owner.authority_guard(WORKBOOK, pending.access.vault)?;
        owner.with_owner_subscription(&pending.subscription, || {
            owner.worker_sessions.workbook.register(&pending)
        })?;
        let weak = Arc::downgrade(&pending);
        let service = Arc::downgrade(owner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let (Some(p), Some(owner)) = (weak.upgrade(), service.upgrade()) else {
                    return;
                };
                if !owner
                    .worker_sessions
                    .workbook
                    .state
                    .lock()
                    .is_ok_and(|s| s.item.as_ref().is_some_and(|v| Arc::ptr_eq(&p, v)))
                {
                    return;
                }
                if !p.live()
                    || p.offer.get().is_some_and(|offer| !offer.live())
                    || owner
                        .with_owner_subscription(&p.subscription, || Ok(()))
                        .is_err()
                {
                    owner.worker_sessions.workbook.withdraw(&p);
                    return;
                }
            }
        });
        Ok(pending)
    }
    pub(super) fn context(&self) -> &str {
        &self.context
    }
    pub(super) fn live(&self) -> bool {
        !self.cancel.is_cancelled()
            && (self.start..self.expires).contains(&now_ms())
            && Instant::now() < self.limit
            && self.renderer.live()
    }

    fn publish<T>(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        take: bool,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let store = owner.store_guard()?;
        self.access.verify(owner, &store)?;
        let _auth = owner.authority_guard(WORKBOOK, self.access.vault)?;
        owner.with_owner_subscription(&self.subscription, || {
            let mut state = owner
                .worker_sessions
                .workbook
                .state
                .lock()
                .map_err(|_| denied())?;
            if !state.item.as_ref().is_some_and(|p| Arc::ptr_eq(self, p))
                || !self.live()
                || self.offer.get().is_some_and(|p| !p.live())
            {
                return Err(denied());
            }
            let result = f()?;
            if take {
                state.retire(false);
            }
            Ok(result)
        })
    }
    pub(super) fn choose(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        chooser: impl FnOnce() -> Result<Option<PathBuf>>,
    ) -> Result<Value> {
        self.publish(owner, false, || Ok(()))?;
        let Some(path) = chooser()? else {
            return Ok(json!({"status":"cancelled"}));
        };
        self.publish(owner, false, || Ok(()))?;
        let root = owner.data_dir().ok_or_else(denied)?;
        let file = match self.access.scope {
            Scope::ArchiveMembers => return self.choose_archive(owner, root, path),
            Scope::WordTable => {
                PublicFile::word_table(root, path, self.access.vault, &|| self.live())?
            }
            Scope::Workbook | Scope::WorkbookDifferences => {
                PublicFile::new(root, path, self.access.vault, &|| self.live())?
            }
            _ => return Err(denied()),
        };
        let details = file.details();
        if self.access.scope == Scope::WorkbookDifferences
            && !details["sheets"]
                .as_array()
                .is_some_and(|rows| rows.len() >= 2)
        {
            return Err(denied());
        }
        self.publish(owner,false,||{
            if self.access.scope == Scope::WordTable {
                file.unchanged()?;
            }
            self.selection.set(file).map_err(|_|denied())?;
            Ok(json!({"status":"chosen","review":self.id,"expiresAtMs":self.expires,"file":details}))
        })
    }
    pub(super) fn review(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        sheet: u32,
        range: String,
    ) -> Result<Value> {
        if self.access.scope != Scope::Workbook || self.offer.get().is_some() {
            return Err(denied());
        }
        let file = self.selection.get().ok_or_else(denied)?;
        let rectangle = file.project(sheet, range, &|| self.live())?;
        let offer = Offer {
            id: fresh(),
            projection: Preview::Single(rectangle),
            expires: self.expires.min(now_ms() + PREVIEW.as_millis() as i64),
            until: self.limit.min(Instant::now() + PREVIEW),
        };
        let Preview::Single(projection) = &offer.projection else {
            return Err(denied());
        };
        let response = json!({"status":"review","review":self.id,"proposal":offer.id,"expiresAtMs":offer.expires,
            "agentId":self.access.agent,"runId":self.access.run,"file":file.details(),"sheet":projection.sheet,
            "range":projection.range,"cells":projection.cells});
        self.publish(owner, false, || {
            self.offer.set(offer).map_err(|_| denied())?;
            Ok(response)
        })
    }
    pub(super) fn review_table(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        index: u32,
        range: String,
    ) -> Result<Value> {
        if self.access.scope != Scope::WordTable || self.offer.get().is_some() {
            return Err(denied());
        }
        self.publish(owner, false, || Ok(()))?;
        let file = self.selection.get().ok_or_else(denied)?;
        let (table, cells) = file.table(index, &range, &|| self.live())?;
        let id = fresh();
        let expires = self.expires.min(now_ms() + PREVIEW.as_millis() as i64);
        let until = self.limit.min(Instant::now() + PREVIEW);
        let proof = word::Approval::new(self, &id, expires, table, range, &cells)?;
        let answer = proof.review(self, &id, expires, &cells)?;
        let offer = Offer {
            id,
            expires,
            until,
            projection: Preview::WordTable(proof),
        };
        drop(cells);
        self.publish(owner, false, || {
            file.unchanged()?;
            if !offer.live() {
                return Err(denied());
            }
            self.offer.set(offer).map_err(|_| denied())?;
            Ok(answer)
        })
    }

    pub(super) fn compare(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        baseline: u32,
        candidate: u32,
        range: String,
    ) -> Result<Value> {
        if self.access.scope != Scope::WorkbookDifferences
            || self.offer.get().is_some()
            || baseline == candidate
        {
            return Err(denied());
        }
        self.publish(owner, false, || Ok(()))?;
        let file = self.selection.get().ok_or_else(denied)?;
        let (before, after) = file.pair(baseline, candidate, range, &|| self.live())?;
        let id = fresh();
        let expires = self.expires.min(now_ms() + PREVIEW.as_millis() as i64);
        let until = self.limit.min(Instant::now() + PREVIEW);
        let result = differences::Comparison::calculate(self, &id, expires, &before, &after)?;
        let answer = result.review(self, &id, expires, &before, &after)?;
        let offer = Offer {
            id,
            expires,
            until,
            projection: Preview::Compared(result),
        };
        // The desktop receives both rectangles for explicit review. The
        // live operation retains no raw cells for this comparison.
        drop((before, after));
        self.publish(owner, false, || {
            file.unchanged()?;
            if !offer.live() {
                return Err(denied());
            }
            self.offer.set(offer).map_err(|_| denied())?;
            Ok(answer)
        })
    }
    pub(super) fn check(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        id: Option<&str>,
    ) -> Result<Value> {
        let offered = self.offer.get();
        if id != offered.map(|o| o.id.as_str()) {
            return Err(denied());
        }
        if self.access.scope == Scope::ArchiveMembers {
            return self.check_archive(owner, id);
        } else {
            let file = self.selection.get().ok_or_else(denied)?;
            file.unchanged()?;
            if matches!(
                self.access.scope,
                Scope::WorkbookDifferences | Scope::WordTable
            ) {
                file.recheck(&|| self.live())?;
            }
        }
        self.publish(owner, false, || {
            Ok(json!({"status":"current","review":self.id,"proposal":id,
            "expiresAtMs":offered.map_or(self.expires,|p|p.expires)}))
        })
    }
    pub(super) fn start(
        self: &Arc<Self>,
        owner: &Arc<OrchestrationService>,
        proposal: &str,
        projection_digest: &str,
    ) -> Result<Value> {
        use sha2::{Digest, Sha256};
        let target = self
            .offer
            .get()
            .filter(|o| o.id == proposal && o.live())
            .ok_or_else(denied)?;
        match &target.projection {
            Preview::ArchiveMembers(proof) if self.access.scope == Scope::ArchiveMembers => {
                proof.verify(self, &|| self.live() && target.live())?;
                if !proof.accepts(projection_digest) {
                    return Err(denied());
                }
            }
            Preview::WordTable(proof) if self.access.scope == Scope::WordTable => {
                if !proof.accepts(projection_digest) {
                    return Err(denied());
                }
                drop(proof.read(self, &|| self.live() && target.live())?);
            }
            Preview::Compared(value) if self.access.scope == Scope::WorkbookDifferences => {
                if !value.accepts(projection_digest) {
                    return Err(denied());
                }
            }
            Preview::Single(view) if self.access.scope == Scope::Workbook => {
                // The renderer hashes the actual displayed selection and ordered
                // values. This check prevents approval of substituted display data.
                // This digest is never stored in the receipt or sent to the Worker.
                let a = &self.access;
                let file = self.selection.get().ok_or_else(denied)?.details();

                let cells = view
                    .cells
                    .iter()
                    .map(|c| (&c.address, c.kind, &c.value))
                    .collect::<Vec<_>>();
                let data = zeroize::Zeroizing::new(
                    serde_json::to_vec(&(
                        "public-workbook-review-v1",
                        &a.generation,
                        &a.run,
                        &a.task,
                        &a.dispatch,
                        &a.agent,
                        &self.context,
                        &self.id,
                        &target.id,
                        &file["name"],
                        &file["digest"],
                        &file["bytes"],
                        view.sheet.index,
                        &view.sheet.name,
                        &view.range,
                        cells,
                    ))
                    .map_err(|_| denied())?,
                );
                if projection_digest != hex::encode(Sha256::digest(data.as_slice())) {
                    return Err(denied());
                }
            }
            _ => return Err(denied()),
        }
        self.publish(owner, true, || {
            if self.access.scope == Scope::ArchiveMembers {
                self.archive.get().ok_or_else(denied)?.unchanged()?;
            }
            Ok(())
        })?;
        let approved = Arc::new(Review {
            owner: Arc::downgrade(owner),
            gate: Mutex::new(()),
            access: self.access.clone(),
            token: target.id.clone(),
            expires: target.expires,
            resource: Resource::Workbook(Box::new(Input::new(self.clone())?)),
        });
        let op = Operation::new(approved)?;
        op.start(owner)?;
        let result = json!({"status":"started","review":self.id,"proposal":target.id,"operationId":op.id,"expiresAtMs":op.expires});
        tokio::spawn(op.run());
        Ok(result)
    }
}
