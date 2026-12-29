//! Human-only reads of aggregate provider costs. These are reference data.
//! They do not confer a billing identity, receipt or permission to spend.
use super::{
    contract::{ErrorCode, OrchestrationError},
    https_route::{Choice, Route},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Weak};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

mod amount;
#[cfg(test)]
mod tests;
mod transport;
mod wire;
use wire::Selection;

type Result<T> = std::result::Result<T, OrchestrationError>;
const COMMAND: &str = "orchestration_cost_report";
const KEY: &str = "cost.report.route.v1";
const EXPIRE: i64 = 90_000;
const RETAIN: i64 = 15 * 60_000;

fn invalid() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::InvalidInput,
        false,
        "orch.error.costReportInvalid",
    )
}
fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.costReportDenied")
}
fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.costReportChanged",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    command: Command,
}

fn secret<'de, D: Deserializer<'de>>(input: D) -> std::result::Result<Zeroizing<String>, D::Error> {
    String::deserialize(input).map(Zeroizing::new)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Status {},
    Review {
        selection: Selection,
        route: Choice,
    },
    Start {
        review: String,
        confirmed: bool,
        #[serde(deserialize_with = "secret")]
        key: Zeroizing<String>,
    },
    Cancel {
        review: String,
    },
    Clear {
        review: String,
    },
}

#[derive(Default)]
pub(super) struct Reports(Mutex<Option<Job>>);

struct Job {
    id: String,
    epoch: u64,
    created: i64,
    selection: Selection,
    route: Choice,
    state: Phase,
    pages: u8,
    bytes: usize,
    total: Option<usize>,
}

enum Phase {
    Pending(Arc<Route>),
    Reading(CancellationToken),
    Terminal {
        status: &'static str,
        reason: Option<&'static str>,
        summary: Option<Value>,
        at: i64,
    },
}

impl Phase {
    fn terminal(
        status: &'static str,
        reason: Option<&'static str>,
        summary: Option<Value>,
    ) -> Self {
        Self::Terminal {
            status,
            reason,
            summary,
            at: now_ms(),
        }
    }
    fn stop(&self) {
        if let Self::Reading(stop) = self {
            stop.cancel();
        }
    }
}

impl Drop for Reports {
    fn drop(&mut self) {
        self.revoke();
    }
}

impl Reports {
    pub(super) fn revoke(&self) {
        if let Some(job) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            job.state.stop();
        }
    }
    fn access<T>(&self, epoch: u64, f: impl FnOnce(&mut Option<Job>) -> Result<T>) -> Result<T> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        let now = now_ms();
        if slot.as_ref().is_some_and(|job| job.epoch != epoch) {
            // A late request cannot displace the new epoch's work.
            return Err(stale());
        }
        if let Some(job) = &mut *slot {
            match &job.state {
                Phase::Pending(_) if !(job.created..job.created + EXPIRE).contains(&now) => {
                    job.state = Phase::terminal("expired", None, None);
                }
                Phase::Terminal { at, .. } if !(*at..*at + RETAIN).contains(&now) => *slot = None,
                _ => {}
            }
        }
        f(&mut slot)
    }
}

impl Job {
    fn view(&self) -> Value {
        let (status, reason, summary) = match &self.state {
            Phase::Pending(_) => ("pending", None, None),
            Phase::Reading(stop) if stop.is_cancelled() => ("cancelling", None, None),
            Phase::Reading(_) => ("reading", None, None),
            Phase::Terminal {
                status,
                reason,
                summary,
                ..
            } => (*status, *reason, summary.as_ref()),
        };
        json!({"review":self.id,"selection":self.selection,"route":self.route,
            "status":status,"reason":reason,"summary":summary,"expiresAtMs":self.created+EXPIRE,
            "pages":self.pages,"bytes":self.bytes,"total":self.total})
    }
}

fn saved(s: &OrchestrationStore) -> Result<Choice> {
    let raw: Option<String> = s
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [KEY], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| denied())?;
    let choice: Choice = raw
        .map(|v| serde_json::from_str(&v).map_err(|_| invalid()))
        .transpose()?
        .unwrap_or_default();
    choice.validate()?;
    Ok(choice)
}

fn save(s: &OrchestrationStore, choice: &Choice) -> Result<()> {
    choice.validate()?;
    s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
        ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
        params![KEY,serde_json::to_string(choice).map_err(|_|invalid())?,now_ms()]).map_err(|_|denied())?;
    Ok(())
}

fn current<'a>(slot: &'a mut Option<Job>, id: &str) -> Result<&'a mut Job> {
    slot.as_mut().filter(|j| j.id == id).ok_or_else(stale)
}

fn present(owner: &OrchestrationService, epoch: u64, generation: &str) -> Result<Value> {
    let choice = {
        let s = owner.store_guard()?;
        if s.generation() != generation {
            return Err(stale());
        }
        saved(&s)?
    };
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    owner.cost_reports.access(epoch, |slot| {
        Ok(json!({"generation":generation,"route":choice,"job":slot.as_ref().map(Job::view)}))
    })
}

fn prepare(
    owner: &OrchestrationService,
    epoch: u64,
    selection: Selection,
    choice: Choice,
) -> Result<()> {
    selection.validate(now_ms())?;
    let route = choice.resolve(owner)?;
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    owner.cost_reports.access(epoch, |slot| {
        if slot.is_some() {
            return Err(stale());
        }
        *slot = Some(Job {
            id: Uuid::new_v4().to_string(),
            epoch,
            created: now_ms(),
            selection,
            route: choice,
            state: Phase::Pending(Arc::new(route)),
            bytes: 0,
            pages: 0,
            total: None,
        });
        Ok(())
    })
}

struct Transfer {
    id: String,
    epoch: u64,
    owner: Weak<OrchestrationService>,
    route: Arc<Route>,
    selection: Selection,
    stop: CancellationToken,
}

impl Transfer {
    fn update(&self, f: impl FnOnce(&mut Job)) -> Result<()> {
        let owner = self.owner.upgrade().ok_or_else(stale)?;
        let _gate = owner.authority_guard(COMMAND, self.epoch)?;
        owner.cost_reports.access(self.epoch, |slot| {
            let job = current(slot, &self.id)?;
            if !matches!(job.state, Phase::Reading(_)) {
                return Err(stale());
            }
            f(job);
            Ok(())
        })
    }

    fn finish(&self, result: std::result::Result<Value, &'static str>) {
        let _ = self.update(|job| {
            if self.stop.is_cancelled() {
                job.state = Phase::terminal("cancelled", None, None);
                return;
            }
            if self
                .route
                .while_current(|| {
                    job.state = match result {
                        Ok(summary) => Phase::terminal("ready", None, Some(summary)),
                        Err(reason) => Phase::terminal("failed", Some(reason), None),
                    };
                })
                .is_err()
            {
                job.state = Phase::terminal("failed", Some("route"), None);
            }
        });
    }
}

fn start(
    owner: &Arc<OrchestrationService>,
    epoch: u64,
    review: &str,
    key: Zeroizing<String>,
) -> Result<()> {
    let transfer = {
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        owner.cost_reports.access(epoch, |slot| {
            let job = current(slot, review)?;
            let Phase::Pending(route) = &job.state else {
                return Err(stale());
            };
            transport::validate_key(job.selection.provider, &key)?;
            job.selection.validate(now_ms())?;
            let transfer = Transfer {
                id: job.id.clone(),
                epoch,
                owner: Arc::downgrade(owner),
                selection: job.selection.clone(),
                route: route.clone(),
                stop: CancellationToken::new(),
            };
            job.state = Phase::Reading(transfer.stop.clone());
            Ok(transfer)
        })?
    };
    let admitted = owner.commit_admitted(COMMAND, epoch, |s| {
        if transfer.stop.is_cancelled() {
            return Err(stale());
        }
        transfer.route.check()?;
        save(s, &transfer.route.choice)
    });
    if let Err(error) = admitted {
        transfer.finish(Err("route"));
        return Err(error);
    }
    tokio::spawn(transport::run(transfer, key));
    Ok(())
}

fn change(owner: &OrchestrationService, epoch: u64, review: &str, clear: bool) -> Result<()> {
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    owner.cost_reports.access(epoch, |slot| {
        let job = current(slot, review)?;
        match (&job.state, clear) {
            (Phase::Pending(_), false) => job.state = Phase::terminal("cancelled", None, None),
            (Phase::Reading(stop), false) => stop.cancel(),
            (Phase::Terminal { .. }, true) => *slot = None,
            _ => return Err(stale()),
        }
        Ok(())
    })
}

fn dispatch(owner: &Arc<OrchestrationService>, epoch: u64, request: Request) -> Result<Value> {
    let generation = &request.generation;
    if !owner.is_primary_writer() || generation != owner.store_guard()?.generation() {
        return Err(denied());
    }
    match request.command {
        Command::Status {} => {}
        Command::Review { selection, route } => prepare(owner, epoch, selection, route)?,
        Command::Start {
            review,
            confirmed: true,
            key,
        } => start(owner, epoch, &review, key)?,
        Command::Cancel { review } => change(owner, epoch, &review, false)?,
        Command::Clear { review } => change(owner, epoch, &review, true)?,
        _ => return Err(denied()),
    }
    present(owner, epoch, generation)
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    if window != "main" {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    tokio::task::spawn_blocking(move || dispatch(&owner, epoch, request))
        .await
        .map_err(|_| denied())?
}
