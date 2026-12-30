//! A bounded, explicitly selected sequence of contiguous signed windows.
//! Keep only the public references beyond the next credential. No path,
//! secret, account name or future login material is stored in the ledger.
use super::*;
use rotation::Rollover;

pub(super) const MAX_WINDOWS: usize = 7;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WindowRef {
    pub slot_ref: String,
    pub credential_generation: String,
    pub starts_at_ms: i64,
    pub expires_at_ms: i64,
}

impl WindowRef {
    pub(super) fn new(generation: &str, proof: &SignedLogin, start: i64) -> Self {
        Self {
            slot_ref: rotation::reference(generation, &proof.login),
            credential_generation: proof.login.identity.generation.to_string(),
            starts_at_ms: start,
            expires_at_ms: proof.expires,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Series {
    pub origin: String,
    pub review: String,
    pub approved_at: i64,
    pub windows: Vec<WindowRef>,
    pub index: usize,
    pub previous_seal: Option<String>,
}

impl Series {
    pub(super) fn project(&self) -> Value {
        let remaining = self.windows.get(self.index..).unwrap_or_default();
        json!({"approvedAtMs":self.approved_at,"windows":remaining,"verified":false})
    }

    pub(super) fn current(&self) -> Result<&WindowRef> {
        if !(2..=MAX_WINDOWS).contains(&self.windows.len())
            || self.approved_at < 0
            || self.approved_at >= self.windows[0].starts_at_ms
            || self.index == 0 && self.previous_seal.is_some()
            || self.index > 0 && self.previous_seal.is_none()
        {
            return Err(invalid());
        }
        self.windows.get(self.index).ok_or_else(invalid)
    }

    pub(super) fn follows(&self, prior: &Self, seal: &str) -> bool {
        self.index.checked_sub(1) == Some(prior.index)
            && self.origin == prior.origin
            && self.approved_at == prior.approved_at
            && self.review == prior.review
            && self.windows == prior.windows
            && self.previous_seal.as_deref() == Some(seal)
    }

    // The admitted scheduler reopens each remaining slot. No skipped
    // window, later revision or partial fall-through is an acceptable plan.
    pub(super) fn prepare(
        &self,
        store: &OrchestrationStore,
        profile: &Path,
        active: &SignedLogin,
        start: i64,
        now: i64,
    ) -> Result<Option<Continuation>> {
        if self.current()? != &WindowRef::new(store.generation(), active, start) {
            return Err(invalid());
        }
        let tail = &self.windows[self.index + 1..];
        if tail.is_empty() {
            return Ok(None);
        }
        let slots = available(profile, &active.login.identity.provider)?;
        let future = upcoming::Candidates::scan(store, profile, active, &slots, now, || Ok(()))?;
        let approved = future.reviewed(tail)?;
        let next = approved.first().ok_or_else(invalid)?;
        Ok(Some(Continuation {
            original: self.clone(),
            login: next.login.clone(),
            start: active.expires,
            expires: next.expires,
        }))
    }
}

pub(super) fn authorize(
    store: &OrchestrationStore,
    snap: &Inventory,
    windows: &[WindowRef],
    review: &str,
    now: i64,
) -> Result<Selection> {
    if !snap.response["rotation"].is_null()
        || !(2..=MAX_WINDOWS).contains(&windows.len())
        || snap.response.get("windowSeries").is_none()
    {
        return Err(invalid());
    }
    let current = snap.response["items"]
        .as_array()
        .and_then(|items| items.iter().position(|row| row["active"] == true))
        .and_then(|index| snap.choices.get(index))
        .ok_or_else(invalid)?;
    if current.1.expires <= now_ms() || windows[0].starts_at_ms != current.1.expires {
        return Err(invalid());
    }
    let verified = snap.upcoming.reviewed(windows)?;
    for item in &verified {
        store.pin_login_witness(&item.login.identity, &item.login.witness, now)?;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let approval = Series {
        origin: id.clone(),
        review: review.to_owned(),
        approved_at: now,
        windows: windows.to_vec(),
        index: 0,
        previous_seal: None,
    };
    let first = verified.first().ok_or_else(invalid)?;
    Ok(Selection {
        profile: store.generation().into(),
        revision: id,
        login: current.1.login.clone(),
        suspended: false,
        rotation: Some(Rollover::series(
            current.1.expires,
            first.login.clone(),
            first.expires,
            approval,
        )),
    })
}

pub(super) struct Continuation {
    original: Series,
    login: Login,
    start: i64,
    expires: i64,
}

impl Continuation {
    // Persist and journal the next appointment in the same transaction as
    // activation. A failed write must roll back the entire transition.
    pub(super) fn schedule(
        self,
        store: &OrchestrationStore,
        selection: &mut Selection,
        seal: String,
        now: i64,
    ) -> Result<()> {
        let mut series = self.original;
        series.index += 1;
        series.previous_seal = Some(seal);
        let row = series.current()?;
        if row.starts_at_ms != self.start
            || row.expires_at_ms != self.expires
            || row.slot_ref != rotation::reference(store.generation(), &self.login)
            || self.start <= now
        {
            return Err(invalid());
        }
        let review = series.review.clone();
        let previous = std::mem::replace(&mut selection.revision, uuid::Uuid::new_v4().to_string());
        selection.rotation = Some(Rollover::series(
            self.start,
            self.login,
            self.expires,
            series,
        ));
        persist(store, selection, now, true)?;
        let seq = event(
            store,
            &selection.login.identity.provider,
            "provider.rotation_scheduled",
            now,
        )?;
        lineage::scheduled(store, selection, Some(previous), &review, now, seq)
    }
}
