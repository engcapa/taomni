//! Approve an immediate successor or contiguous signed future windows.
//! Only a verified server-side inventory may supply the actual logins.
use super::*;

#[path = "lineage.rs"]
pub(in crate::orchestration) mod lineage;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rollover {
    at_ms: i64,
    next: Login,
    expires: i64,
    // Only scheduleNext supplied this exact, freshly verified start.
    // Omit absent fields so previously sealed plans remain verifiable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    series: Option<series::Series>,
}

impl Rollover {
    pub(super) fn series(at_ms: i64, next: Login, expires: i64, series: series::Series) -> Self {
        Self {
            at_ms,
            next,
            expires,
            window_start: Some(at_ms),
            series: Some(series),
        }
    }

    fn verify(
        &self,
        store: &OrchestrationStore,
        profile: &Path,
        provider: &str,
        now: i64,
    ) -> Result<Option<series::Continuation>> {
        let active = signed(store, profile, provider, self.next.slot.as_deref(), now)?
            .ok_or_else(invalid)?;
        if active.login != self.next || active.expires != self.expires {
            return Err(invalid());
        }
        match &self.series {
            Some(sequence) => sequence.prepare(store, profile, &active, self.at_ms, now),
            None => Ok(None),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Decision {
    review: String,
    confirmed: bool,
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Schedule {
        #[serde(rename = "slotRef")]
        slot_ref: String,
    },
    ScheduleNext {
        #[serde(rename = "slotRef")]
        slot_ref: String,
        #[serde(rename = "startsAtMs")]
        starts_at_ms: i64,
        #[serde(rename = "expiresAtMs")]
        expires_at_ms: i64,
    },
    ScheduleSeries {
        windows: Vec<series::WindowRef>,
    },
    CancelSeries {
        #[serde(rename = "approvedAtMs")]
        approved_at_ms: i64,
        windows: Vec<series::WindowRef>,
    },
    Cancel {},
}

pub(super) fn eligible(first: &SignedLogin, next: &SignedLogin) -> bool {
    let source = &first.login;
    let target = &next.login;
    let a = &source.identity;
    let b = &target.identity;
    first.expires > 0
        && first.expires <= 8_640_000_000_000_000
        && next.expires > first.expires
        && source.slot != target.slot
        && target.slot.is_some()
        && source.witness != target.witness
        && source.ceiling == target.ceiling
        && first.scope == next.scope
        && a.provider == b.provider
        && a.issuer == b.issuer
        && a.account == b.account
        && a.key_id == b.key_id
        && a.instance == b.instance
        && b.generation > a.generation
        && b.proof_id != a.proof_id
}

pub(super) fn reference(generation: &str, login: &Login) -> String {
    hash(&json!(["taomni.account.slot.v1", generation, login]))
}

pub(super) fn project(
    prior: &Option<Selection>,
    choices: &[(String, SignedLogin)],
    rows: &mut [Value],
    generation: &str,
) -> Value {
    if let Some(rotation) = prior.as_ref().and_then(|s| s.rotation.as_ref()) {
        let target = reference(generation, &rotation.next);
        let mut plan = json!({
            "atMs":rotation.at_ms,
            "slotRef":target,
            "accountAlias":rotation.next.identity.account_alias(generation),
            "credentialGeneration":rotation.next.identity.generation.to_string(),
            "available":choices.iter().any(|(id,_)|id==&target)
        });
        if let Some(series) = &rotation.series {
            plan["series"] = series.project();
        }
        return plan;
    }
    if let Some(idx) = rows.iter().position(|v| v["active"] == true) {
        let first = &choices[idx].1;
        for (row, (_, next)) in rows.iter_mut().zip(choices) {
            if eligible(first, next) {
                row["rotateAtMs"] = json!(first.expires);
            }
        }
    }
    Value::Null
}

pub(super) fn decide(
    service: &OrchestrationService,
    store: &OrchestrationStore,
    epoch: u64,
    req: &Request,
    decision: &Decision,
) -> Result<Value> {
    if !decision.confirmed || decision.review.len() != 64 {
        return Err(invalid());
    }
    let now = now_ms();
    let snap = inventory(service, store, epoch, req, now)?;
    if snap.response["review"] != decision.review {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    let selection = match &decision.action {
        Action::ScheduleSeries { windows } => {
            series::authorize(store, &snap, windows, &decision.review, now)?
        }
        Action::Schedule { slot_ref } | Action::ScheduleNext { slot_ref, .. } => {
            if !snap.response["rotation"].is_null() {
                return Err(invalid());
            }
            let active = snap.response["items"]
                .as_array()
                .and_then(|list| list.iter().position(|row| row["active"] == true))
                .ok_or_else(invalid)?;
            let first = &snap.choices[active].1;
            let next = match &decision.action {
                Action::ScheduleNext {
                    starts_at_ms,
                    expires_at_ms,
                    ..
                } => snap
                    .upcoming
                    .exact(slot_ref, *starts_at_ms, *expires_at_ms)?,
                Action::Schedule { .. } => {
                    &snap
                        .choices
                        .iter()
                        .find(|(id, _)| id == slot_ref)
                        .ok_or_else(invalid)?
                        .1
                }
                _ => return Err(invalid()),
            };
            if !eligible(first, next) || first.expires <= now_ms() {
                return Err(invalid());
            }
            // A signed successor cannot subsequently reuse this proof for
            // different bytes, even if the scheduled change gets cancelled.
            store.pin_login_witness(&next.login.identity, &next.login.witness, now)?;
            Selection {
                profile: req.generation.clone(),
                revision: uuid::Uuid::new_v4().to_string(),
                login: first.login.clone(),
                suspended: false,
                rotation: Some(Rollover {
                    at_ms: first.expires,
                    next: next.login.clone(),
                    expires: next.expires,
                    series: None,
                    window_start: match &decision.action {
                        Action::ScheduleNext { starts_at_ms, .. } => Some(*starts_at_ms),
                        _ => None,
                    },
                }),
            }
        }
        Action::Cancel {} | Action::CancelSeries { .. } => {
            let mut prior = chosen(store, &req.provider)?.ok_or_else(invalid)?;
            let rotation = prior.rotation.take().ok_or_else(invalid)?;
            match (&decision.action, &rotation.series) {
                (Action::Cancel {}, None) => {}
                (
                    Action::CancelSeries {
                        windows,
                        approved_at_ms,
                    },
                    Some(series),
                ) if !windows.is_empty()
                    && series.approved_at == *approved_at_ms
                    && series.windows.get(series.index..) == Some(windows.as_slice()) => {}
                _ => return Err(invalid()),
            }
            if prior.login.identity.provider != req.provider
                || prior.profile != req.generation
                || prior.suspended
            {
                return Err(invalid());
            }
            prior.revision = uuid::Uuid::new_v4().to_string();
            prior
        }
    };
    let schedule = selection.rotation.is_some();
    let previous = chosen(store, &req.provider)?.map(|p| p.revision);
    persist(store, &selection, now, schedule)?;
    let mut fresh = inventory(service, store, epoch, req, now_ms())?.response;
    if let Some(change) = &selection.rotation {
        let checked = if let Action::ScheduleSeries { windows } = &decision.action {
            fresh["rotation"]["available"] == false
                && fresh["rotation"]["series"]
                    == json!({
                        "windows":windows,"approvedAtMs":now,"verified":true,
                    })
                && fresh["rotation"]["nextWindow"] == json!(windows[0])
        } else if let Action::ScheduleNext {
            starts_at_ms,
            expires_at_ms,
            slot_ref,
        } = &decision.action
        {
            fresh["rotation"]["available"] == false
                && fresh["rotation"]["nextWindow"]
                    == json!({
                        "slotRef":slot_ref, "startsAtMs":starts_at_ms, "expiresAtMs":expires_at_ms,
                        "credentialGeneration":change.next.identity.generation.to_string(),
                    })
        } else {
            fresh["rotation"]["available"] == true
        };
        if !checked
            || fresh["requiresSelection"] != false
            || fresh["rotation"]["slotRef"] != reference(&req.generation, &change.next)
            || change.at_ms <= now_ms()
        {
            return Err(invalid());
        }
    } else if !fresh["rotation"].is_null() {
        return Err(invalid());
    }
    let kind = if schedule {
        "provider.rotation_scheduled"
    } else {
        "provider.rotation_cancelled"
    };
    let seq = event(store, &req.provider, kind, now)?;
    if schedule {
        lineage::scheduled(store, &selection, previous, &decision.review, now, seq)?;
    }
    let target = if schedule {
        &fresh["rotation"]
    } else {
        &snap.response["rotation"]
    };
    let approved = target["series"]["approvedAtMs"].clone();
    fresh["rotationReceipt"] = json!({
        "kind": if schedule {"schedule"} else {"cancel"},
        "review":decision.review,
        "atMs":target["atMs"],
        "slotRef":target["slotRef"],
    });
    if let Action::ScheduleNext { expires_at_ms, .. } = &decision.action {
        fresh["rotationReceipt"]["kind"] = json!("scheduleNext");
        fresh["rotationReceipt"]["expiresAtMs"] = json!(expires_at_ms);
    }
    if let Action::ScheduleSeries { windows } | Action::CancelSeries { windows, .. } =
        &decision.action
    {
        fresh["rotationReceipt"]["kind"] = json!(if schedule {
            "scheduleSeries"
        } else {
            "cancelSeries"
        });
        fresh["rotationReceipt"]["windows"] = json!(windows);
        fresh["rotationReceipt"]["approvedAtMs"] = approved;
    }
    Ok(fresh)
}

// Called only inside the supervisor's original admitted writer transaction.
// A missing or changed successor freezes that selection without preventing
// independent providers from being scheduled. Never rewrite a dispatch pin.
pub(in crate::orchestration) fn due(store: &OrchestrationStore, now: i64) -> Result<()> {
    let Some(profile) = store
        .conn
        .path()
        .map(Path::new)
        .filter(|p| p.file_name() == Some("orchestration.db".as_ref()))
        .and_then(Path::parent)
    else {
        return Ok(());
    };
    for provider in ["claude-code", "codex", "google-gemini", "deepseek"] {
        let ready: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1
             AND json_extract(value_json,'$.rotation.at_ms')<=?2)",
                params![key(provider), now],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check signed successor deadline", e))?;
        if !ready {
            continue;
        }
        let mut selection = chosen(store, provider)?.ok_or_else(invalid)?;
        let pending = lineage::Pending::from_selection(&selection);
        let next = selection.rotation.take().ok_or_else(invalid)?;
        if selection.login.identity.provider != provider {
            return Err(invalid());
        }
        let continuation = if !selection.suspended
            && selection.profile == store.generation()
            && next.at_ms <= now
            && now < next.expires
            && pending
                .verified_window(store, provider, now, next.series.as_ref())
                .unwrap_or(false)
        {
            next.verify(store, profile, provider, now)
        } else {
            Err(invalid())
        };
        let valid = continuation.is_ok();
        selection.revision = uuid::Uuid::new_v4().to_string();
        let kind = if valid {
            selection.login = next.next;
            "provider.rotation_applied"
        } else {
            selection.suspended = true;
            "provider.rotation_blocked"
        };
        persist(store, &selection, now, valid)?;
        let seq = event(store, provider, kind, now)?;
        if let Ok(following) = continuation {
            let seal = pending.complete(store, &selection, now, seq)?;
            if let Some(change) = following {
                change.schedule(store, &mut selection, seal.ok_or_else(invalid)?, now)?;
            }
        }
    }
    Ok(())
}
