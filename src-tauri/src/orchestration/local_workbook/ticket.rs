//! A consumed choice can never prepare a second rectangle. Replacing a
//! choice discards any unread values, including when Clear overtakes Choose.
use super::*;

pub(super) struct Decision {
    pub id: String,
    pub sheet: viewer::Sheet,
    pub reference: String,
    pub area: viewer::Area,
}

// Worker XLSX decisions remain sheet-only. A desktop choice additionally
// binds the exact format and grid to the original source descriptor.
pub(super) enum Grid {
    Worksheet(viewer::Sheet),
    WordTable(viewer::word::Table),
    Csv(viewer::csv::Layout),
}

pub(super) struct OwnerDecision {
    pub id: String,
    pub grid: Grid,
    pub reference: String,
    pub area: viewer::Area,
}

impl From<Decision> for OwnerDecision {
    fn from(d: Decision) -> Self {
        Self {
            id: d.id,
            grid: Grid::Worksheet(d.sheet),
            reference: d.reference,
            area: d.area,
        }
    }
}

impl OwnerDecision {
    pub(super) fn describe(&self, mut reply: Value) -> Value {
        match &self.grid {
            Grid::Worksheet(sheet) => reply["sheet"] = json!(sheet),
            Grid::WordTable(table) => reply["table"] = json!(table),
            Grid::Csv(layout) => reply["layout"] = json!(layout),
        }
        reply
    }
    pub(super) fn project(
        &self,
        bytes: &[u8],
        live: &dyn Fn() -> bool,
    ) -> Result<Vec<viewer::Cell>> {
        match &self.grid {
            Grid::Worksheet(sheet) => viewer::project(bytes, sheet, self.area, live),
            Grid::WordTable(table) => viewer::word::project(bytes, *table, self.area, live),
            Grid::Csv(layout) => viewer::csv::project(bytes, *layout, self.area, live),
        }
        .map_err(|_| denied())
    }
}

pub(super) struct Ticket {
    pub kind: Format,
    pub id: String,
    pub operation: String,
    pub renderer: u64,
    pub subscription: String,
    pub context: String,
    pub epoch: u64,
    pub started: i64,
    pub until: Instant,
    pub phase: AtomicU8,
    pub cancel: CancellationToken,
    pub source: OnceLock<source::Source>,
    pub pair: OnceLock<pair::Selection>,
    pub decision: OnceLock<OwnerDecision>,
    pub authorized: OnceLock<i64>,
    pub output: Mutex<Option<Vec<viewer::Cell>>>,
    pub registry: Weak<PluginRegistry>,
}
impl Ticket {
    pub fn new(
        renderer: u64,
        subscription: String,
        context: String,
        epoch: u64,
        registry: Weak<PluginRegistry>,
        kind: Format,
    ) -> Self {
        Self {
            id: fresh(),
            operation: fresh(),
            kind,
            renderer,
            subscription,
            context,
            epoch,
            started: now_ms(),
            until: Instant::now() + TTL,
            phase: AtomicU8::new(PICKER),
            cancel: CancellationToken::new(),
            source: OnceLock::new(),
            pair: OnceLock::new(),
            decision: OnceLock::new(),
            authorized: OnceLock::new(),
            output: Mutex::new(None),
            registry,
        }
    }
    pub fn expires(&self) -> i64 {
        self.started + TTL.as_millis() as i64
    }
    pub fn live(&self) -> bool {
        !self.cancel.is_cancelled()
            && Instant::now() < self.until
            && (self.started..self.expires()).contains(&now_ms())
    }
    pub fn expect(&self, p: u8) -> Result<()> {
        if self.phase.load(Ordering::Acquire) != p || !self.live() {
            return Err(denied());
        }
        Ok(())
    }
    pub fn transition(&self, from: u8, to: u8) -> Result<()> {
        if from >= VISIBLE || from + 1 != to || !self.live() {
            return Err(denied());
        }
        self.phase
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| denied())
    }
    pub fn file(&self) -> Result<&source::Source> {
        self.source
            .get()
            .filter(|f| f.kind == self.kind)
            .ok_or_else(denied)
    }
    fn has_source(&self) -> bool {
        if self.kind == Format::FilePair {
            self.pair.get().is_some()
                && self.source.get().is_none()
                && self.decision.get().is_none()
        } else {
            self.pair.get().is_none() && self.file().is_ok()
        }
    }
    pub fn confirm_format(&self, kind: Format) -> Result<()> {
        if kind != self.kind || !self.has_source() {
            return Err(denied());
        }
        self.live().then_some(()).ok_or_else(denied)
    }
    pub fn target(&self, id: &str) -> Result<&OwnerDecision> {
        self.decision
            .get()
            .filter(|d| d.id == id && self.live() && self.file().is_ok_and(|f| f.matches(d)))
            .ok_or_else(denied)
    }
    pub fn permitted(&self, id: &str, confirmed: bool, private: bool) -> Result<&OwnerDecision> {
        self.expect(REVIEW)?;
        if !confirmed || !private || self.authorized.get().is_some() {
            return Err(denied());
        }
        self.target(id)
    }
    fn stop(&self) {
        self.cancel.cancel();
        self.output.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

#[derive(Default)]
struct Active {
    item: Option<Arc<Ticket>>,
    closed: VecDeque<(String, String)>,
}
impl Active {
    fn used(&self, sub: &str, context: &str) -> bool {
        self.closed.iter().any(|(s, c)| s == sub && c == context)
    }
    fn remember(&mut self, sub: &str, context: &str) {
        if !self.used(sub, context) {
            if self.closed.len() == 128 {
                self.closed.pop_front();
            }
            self.closed.push_back((sub.into(), context.into()));
        }
    }
    fn terminate(&mut self) {
        if let Some(ticket) = self.item.take() {
            self.remember(&ticket.subscription, &ticket.context);
            ticket.stop();
        }
    }
}

#[derive(Default)]
pub(in crate::orchestration) struct Manager {
    active: Mutex<Active>,
    pub(super) picker: Mutex<()>,
    pub(super) reading: Mutex<()>,
}
impl Manager {
    pub(in crate::orchestration) fn revoke(&self) {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .terminate();
    }
    pub(super) fn register(&self, ticket: Arc<Ticket>) -> Result<()> {
        let mut held = self.active.lock().map_err(|_| denied())?;
        if !ticket.live()
            || held.used(&ticket.subscription, &ticket.context)
            || held.item.as_ref().is_some_and(|v| {
                (v.context == ticket.context && v.subscription == ticket.subscription)
                    || (v.kind != ticket.kind && v.live())
            })
        {
            return Err(denied());
        }
        held.terminate();
        held.item = Some(ticket);
        Ok(())
    }
    pub(super) fn clear(&self, sub: &str, context: &str, id: Option<&str>, kind: Format) {
        let mut slot = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if slot.item.as_ref().is_some_and(|v| {
            v.kind == kind
                && v.context == context
                && v.subscription == sub
                && id.is_none_or(|i| v.id == i)
        }) {
            slot.terminate();
        } else if id.is_none() {
            slot.remember(sub, context);
        }
    }
    pub(super) fn get(
        &self,
        sub: &str,
        context: &str,
        id: &str,
        epoch: u64,
        renderer: u64,
    ) -> Result<Arc<Ticket>> {
        self.active
            .lock()
            .map_err(|_| denied())?
            .item
            .as_ref()
            .filter(|t| {
                t.subscription == sub
                    && t.context == context
                    && t.id == id
                    && t.epoch == epoch
                    && t.renderer == renderer
                    && t.live()
                    && t.has_source()
            })
            .cloned()
            .ok_or_else(denied)
    }
    pub(super) fn pinned<T>(&self, t: &Arc<Ticket>, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let slot = self.active.lock().map_err(|_| denied())?;
        if !t.live() || !slot.item.as_ref().is_some_and(|v| Arc::ptr_eq(v, t)) {
            return Err(denied());
        }
        f()
    }
}

#[derive(Clone)]
pub(super) struct Job {
    pub client: Arc<Client>,
    pub ticket: Arc<Ticket>,
}

impl Job {
    pub fn discard(&self) {
        let t = &self.ticket;
        self.client
            .owner
            .local_workbook
            .clear(&t.subscription, &t.context, Some(&t.id), t.kind);
    }
}
