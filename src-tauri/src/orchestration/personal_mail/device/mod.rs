//! Human-only device calendar. A listing yields short-lived selection
//! tokens. Removal needs another exact, independently confirmed review.
use super::{Access, Action, COMMAND, Catalog, Intent, Phase, Plan, Result, denied, unavailable};
use crate::orchestration::store::now_ms;
use journal::{Effect, Pending, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use taomni_mail_api::local_calendar::{Action as Rpc, Event, availability::Window};
use taomni_plugin_services::OperationKind;
use uuid::Uuid;

mod availability;
mod evidence;
mod journal;
#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Command {
    Status {
        account_ref: String,
    },
    Review {
        account_ref: String,
        input: Input,
    },
    ReviewRemoval {
        source_review: String,
        event_ref: String,
    },
    Dismiss {
        review: String,
    },
    ConfirmAvailability {
        review: String,
        window: Window,
        confirmed: bool,
    },
    Confirm {
        review: String,
        mode: Mode,
        confirmed: bool,
    },
}

impl Command {
    pub fn writes(&self) -> bool {
        matches!(
            self,
            Self::Confirm {
                mode: Mode::Create | Mode::Remove,
                ..
            }
        )
    }
    pub fn reviewing(&self) -> bool {
        matches!(self, Self::Review { .. } | Self::ReviewRemoval { .. })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    Create,
    List,
    Availability,
    Remove,
    Recover,
}

#[derive(Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Input {
    Create {
        title: String,
        start_ms: i64,
        end_ms: i64,
        offset_minutes: i16,
    },
    List {},
    Availability {
        window: Window,
    },
    Recover {},
}

#[derive(Clone)]
pub(super) struct Choice {
    key: String,
    event: Event,
}

pub(super) struct Book {
    pub plan: Arc<Plan>,
    events: Vec<Choice>,
}

pub(super) enum Decision {
    List,
    Availability(Window),
    Create(Event),
    Remove { source: Arc<Book>, choice: Choice },
    Recover(Pending),
}

impl Decision {
    fn review(input: Input, pending: Option<Pending>, epoch: u64, now: i64) -> Result<Self> {
        match (input, pending) {
            (
                Input::Create {
                    title,
                    start_ms,
                    end_ms,
                    offset_minutes,
                },
                None,
            ) => {
                let event = Event {
                    id: Uuid::new_v4().to_string(),
                    title,
                    start_ms,
                    end_ms,
                    offset_minutes,
                };
                if !evidence::safe(&event, epoch) || !event.can_create(now) {
                    return Err(denied());
                }
                Ok(Self::Create(event))
            }
            (Input::List {}, None) => Ok(Self::List),
            (Input::Availability { window }, None) if window.current(now) => {
                Ok(Self::Availability(window))
            }
            (Input::Recover {}, Some(item)) => Ok(Self::Recover(item)),
            _ => Err(denied()),
        }
    }
    fn mode(&self) -> Mode {
        match self {
            Self::List => Mode::List,
            Self::Availability(_) => Mode::Availability,
            Self::Create(_) => Mode::Create,
            Self::Remove { .. } => Mode::Remove,
            Self::Recover(_) => Mode::Recover,
        }
    }
    pub fn action(&self) -> Action {
        match self {
            Self::List | Self::Recover(_) => Action::DeviceList,
            Self::Availability(_) => Action::DeviceAvailability,
            Self::Create(_) => Action::DeviceCreate,
            Self::Remove { .. } => Action::DeviceRemove,
        }
    }
    pub fn source(&self) -> Option<&Arc<Book>> {
        match self {
            Self::Remove { source, .. } => Some(source),
            _ => None,
        }
    }
    pub fn preview(&self) -> Value {
        let mut view = json!({"mode":self.mode()});
        match self {
            Self::List => {}
            Self::Availability(window) => view["window"] = json!(window),
            Self::Create(event) => view["event"] = evidence::visible(event),
            Self::Remove { source, choice } => {
                view["sourceReview"] = json!(source.plan.review);
                view["eventRef"] = json!(choice.key);
                view["event"] = evidence::visible(&choice.event);
            }
            Self::Recover(item) => {
                view["startedAtMs"] = json!(item.started);
                view["operation"] = json!(item.effect());
            }
        }
        view
    }
}

impl Access<'_> {
    pub(super) fn device_calendar(&self, command: Command) -> Result<Value> {
        match command {
            Command::Status { account_ref } => {
                let (catalog, item) = self.device_status(&account_ref)?;
                self.release(
                    &catalog,
                    self.session.device_host.get().map(|r| r.as_ref()),
                    |phase| {
                        if !matches!(phase,Phase::Accounts(c) if Arc::ptr_eq(c,&catalog)) {
                            return Err(denied());
                        }
                        Ok(json!({"accountRef":account_ref,"pending":item.map(|p|p.effect())}))
                    },
                )
            }
            Command::Review { account_ref, input } => {
                let (_, pending) = self.device_status(&account_ref)?;
                let decision = Decision::review(input, pending, self.session.epoch, now_ms())?;
                self.review_intent(account_ref, Intent::Device(decision))
            }
            Command::ReviewRemoval {
                source_review,
                event_ref,
            } => {
                let (source, choice) = self.session.access(|phase| {
                    let Phase::Device(_, book) = phase else {
                        return Err(denied());
                    };
                    book.plan.check_time()?;
                    if book.plan.review != source_review
                        || book.plan.permission.action != Action::DeviceList
                    {
                        return Err(denied());
                    }
                    let choice = book
                        .events
                        .iter()
                        .find(|v| v.key == event_ref)
                        .ok_or_else(denied)?;
                    Ok((book.clone(), choice.clone()))
                })?;
                self.review_intent(
                    source.plan.account_ref.clone(),
                    Intent::Device(Decision::Remove { source, choice }),
                )
            }
            Command::Dismiss { review } => {
                self.current()?;
                self.session.access(|phase| {
                    let Phase::Review(catalog, plan) = phase else {
                        return Err(denied());
                    };
                    let Intent::Device(decision) = &plan.intent else {
                        return Err(denied());
                    };
                    if plan.review != review {
                        return Err(denied());
                    }
                    *phase = if let Some(source) = decision.source() {
                        source.plan.check_time()?;
                        Phase::Device(catalog.clone(), source.clone())
                    } else {
                        Phase::Accounts(catalog.clone())
                    };
                    Ok(json!({"review":review,"dismissed":true}))
                })
            }
            Command::Confirm {
                review,
                mode,
                confirmed,
            } => self.confirm_calendar(&review, mode, confirmed, None),
            Command::ConfirmAvailability {
                review,
                window,
                confirmed,
            } => self.confirm_calendar(&review, Mode::Availability, confirmed, Some(window)),
        }
    }

    fn device_status(&self, account_ref: &str) -> Result<(Arc<Catalog>, Option<Pending>)> {
        let catalog = self.session.access(|phase| {
            let Phase::Accounts(catalog) = phase else {
                return Err(denied());
            };
            Ok(catalog.clone())
        })?;
        catalog.verify()?;
        let record = super::authority::installed(&self.registry, Action::DeviceList)?;
        if self.session.mail_version.get() != Some(&record.manifest.version) {
            return Err(denied());
        }
        if self.session.device_host.get().is_none() {
            let reader = super::Reader::bind(&self.registry, &record).map_err(|_| unavailable())?;
            self.session
                .device_host
                .set(Arc::new(reader))
                .map_err(|_| denied())?;
        }
        self.session
            .device_host
            .get()
            .ok_or_else(denied)?
            .verify(&self.registry)
            .map_err(|_| denied())?;
        let account = catalog.get(account_ref)?.id.as_str();
        let item = journal::pending(&*self.owner.store_guard()?, account)?;
        Ok((catalog, item))
    }

    fn confirm_calendar(
        &self,
        review: &str,
        mode: Mode,
        confirmed: bool,
        expected: Option<Window>,
    ) -> Result<Value> {
        let _serial = self
            .owner
            .personal_mail
            .1
            .try_lock()
            .map_err(|_| unavailable())?;
        let (catalog, plan) = self.session.consume(review, confirmed)?;
        let Intent::Device(decision) = &plan.intent else {
            return Err(denied());
        };
        if !availability::matches(decision, mode, expected, now_ms())
            || decision.action() != plan.permission.action
            || matches!(mode, Mode::Create | Mode::Remove)
                != (self.permit.kind() == OperationKind::WriteData)
        {
            return Err(denied());
        }
        if let Some(original) = decision.source() {
            original.plan.check_time()?;
            if !Arc::ptr_eq(&plan.reader, &original.plan.reader)
                || original.plan.account_ref != plan.account_ref
            {
                return Err(denied());
            }
        }
        let admitted = self.protect(&catalog, &plan, &plan.permission)?;
        let account = catalog.get(&plan.account_ref)?.id.as_str();
        let epoch = self.session.epoch;
        let call = |request: Rpc| {
            admitted.authorized()?;
            let result = plan
                .reader
                .local_calendar(
                    &self.registry,
                    account,
                    request,
                    plan.permission.grant.expires_at_ms,
                    &self.permit,
                    self.until.min(plan.deadline),
                    &self.session.request_id,
                    &self.session.stop,
                    || admitted.authorized().is_ok(),
                )
                .map_err(|_| unavailable())?;
            admitted.authorized()?;
            Ok(result)
        };
        let current = journal::pending(&*self.owner.store_guard()?, account)?;
        let mut value = json!({
            "review":review,"accountRef":plan.account_ref,"action":decision.action().name(),
            "expiresAtMs":plan.permission.grant.expires_at_ms,"mode":mode
        });
        if let Decision::Availability(window) = decision {
            let summary = availability::read(*window, current.as_ref(), call)?;
            admitted.authorized()?;
            value["summary"] = json!(summary);
            return self.release(&catalog, Some(&plan.reader), |phase| {
                plan.check_time()?;
                if !matches!(phase, Phase::Running) || !window.current(now_ms()) {
                    return Err(denied());
                }
                *phase = Phase::AvailabilityResult(catalog.clone(), plan.clone());
                Ok(value)
            });
        }
        if matches!(decision, Decision::List) {
            if current.is_some() {
                return Err(denied());
            }
            let rows = evidence::entries(call(Rpc::List {})?, epoch)?;
            let book = Arc::new(Book {
                events: rows,
                plan: plan.clone(),
            });
            value["rows"] = book.view();
            admitted.authorized()?;
            return self.release(&catalog, Some(&plan.reader), |phase| {
                plan.check_time()?;
                if !matches!(phase, Phase::Running) {
                    return Err(denied());
                }
                *phase = Phase::Device(catalog.clone(), book);
                Ok(value)
            });
        }
        let (item, status) = match (decision, current) {
            (Decision::Recover(item), Some(live)) if *item == live => {
                (live, evidence::recover(account, item, call)?)
            }
            (
                Decision::Create(event)
                | Decision::Remove {
                    choice: Choice { event, .. },
                    ..
                },
                None,
            ) => {
                let effect = if mode == Mode::Create {
                    Effect::Create
                } else {
                    Effect::Remove
                };
                if !evidence::safe(event, epoch)
                    || effect == Effect::Create && !event.can_create(now_ms())
                {
                    return Err(denied());
                }
                let item = Pending::new(account, event, effect);
                let status = evidence::perform(
                    account,
                    event,
                    &item,
                    || {
                        admitted.authorized()?;
                        self.owner.commit_admitted(COMMAND, epoch, |s| {
                            plan.permission.authorize(s, epoch, now_ms())?;
                            journal::prepare(s, account, &item)
                        })
                    },
                    call,
                )?;
                (item, status)
            }
            _ => return Err(denied()),
        };
        admitted.authorized()?;
        self.owner.commit_admitted(COMMAND, epoch, |s| {
            plan.permission.authorize(s, epoch, now_ms())?;
            journal::finish(s, account, &item, status)
        })?;
        value["status"] = json!(status.label());
        value["operation"] = json!(item.effect());
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::Shown(catalog.clone(), plan.reader.clone(), None);
            Ok(value)
        })
    }
}
