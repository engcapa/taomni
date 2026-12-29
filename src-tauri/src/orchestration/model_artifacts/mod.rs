//! Main-window management of immutable local model data. No endpoint,
//! file path, sidecar or worker capability can be supplied by a client.
use super::{
    contract::{ErrorCode, OrchestrationError as Error},
    https_route::{Choice, Route},
    service::OrchestrationService as Owner,
    store::{OrchestrationStore, now_ms},
};
use catalog::Model;
use disk::{Folder, Stamp};
use jobs::{Job, Work};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

mod catalog;
mod disk;
mod jobs;
#[cfg(target_os = "linux")]
pub(super) mod reader;
#[cfg(test)]
mod tests;

const COMMAND: &str = "orchestration_model_artifacts";
const TTL: i64 = 60_000;
type Result<T> = std::result::Result<T, Error>;
fn issue(key: &str) -> Error {
    Error::new(ErrorCode::Conflict, false, key)
}
fn denied() -> Error {
    Error::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.modelArtifactDenied",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    action: Action,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    List {},
    Prepare {
        model_id: String,
        operation: Operation,
        route: Option<Choice>,
    },
    Decide {
        model_id: String,
        review_id: String,
        operation: Operation,
        confirmed: bool,
    },
    Cancel {
        model_id: String,
        job_id: String,
    },
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Operation {
    Download,
    Verify,
    Remove,
}

#[derive(Default)]
pub(super) struct Manager(Mutex<State>);

#[derive(Default)]
struct State {
    pending: Option<Review>,
    jobs: HashMap<&'static str, Arc<Job>>,
}

struct Review {
    id: String,
    epoch: u64,
    until: i64,
    model: &'static Model,
    operation: Operation,
    stamp: Option<Stamp>,
    route: Option<Arc<Route>>,
}

impl Manager {
    pub(super) fn revoke(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.pending = None;
        state.jobs.retain(|_, job| {
            job.stop();
            // Do not allow a second writer until the old I/O future has stopped.
            job.running()
        });
    }
}

fn load(store: &OrchestrationStore) -> Result<Choice> {
    let value: Option<String> = store
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key='model.download.route.v1'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| denied())?;
    let route: Choice = value
        .map(|v| serde_json::from_str(&v).map_err(|_| denied()))
        .transpose()?
        .unwrap_or_default();
    route.validate()?;
    Ok(route)
}

fn save(owner: &Owner, epoch: u64, route: &Choice) -> Result<()> {
    route.validate()?;
    owner.commit_admitted(COMMAND,epoch,|store|{
        store.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES('model.download.route.v1',?1,?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            rusqlite::params![serde_json::to_string(route).map_err(|_|denied())?,now_ms()]
        ).map_err(|_|denied())?;
        Ok(())
    })
}

fn storage(stamp: Option<&Stamp>) -> &'static str {
    match stamp {
        None => "none",
        Some(stamp) if stamp.installed => "final",
        Some(_) => "partial",
    }
}

fn list(owner: &Owner, state: &State) -> Result<Value> {
    let store = owner.store_guard()?;
    let route = load(&store)?;
    drop(store);
    let directory = Folder::open(owner.data_dir().ok_or_else(denied)?, false)?;
    let mut items = Vec::new();
    for model in catalog::models()? {
        let stamp = directory
            .as_ref()
            .map(|d| d.inspect(model))
            .transpose()?
            .flatten();
        let phase = match &stamp {
            None => "missing",
            Some(s) if s.installed => "unverified",
            Some(_) => "paused",
        };
        let mut row = json!({"model":model,"receivedBytes":stamp.as_ref().map_or(0,|s|s.bytes),
            "storage":storage(stamp.as_ref()),"phase":phase,"restarted":false,"jobId":null,"problem":null});
        if let Some(job) = state.jobs.get(model.id.as_str()) {
            job.project(&mut row, stamp.as_ref())?;
        }
        items.push(row);
    }
    Ok(json!({"generation":owner.generation(),"items":items,"route":route}))
}

fn ensure_room(folder: &Folder, state: &State, model: &Model, stamp: Option<&Stamp>) -> Result<()> {
    let mut needed = disk::RESERVE + model.bytes.saturating_sub(stamp.map_or(0, |s| s.bytes));
    for (id, job) in &state.jobs {
        needed = needed.saturating_add(job.reserved(catalog::find(id)?.bytes)?);
    }
    if folder.free()? < needed {
        return Err(issue("orch.error.modelSpace"));
    }
    Ok(())
}

fn prepare(
    owner: &Arc<Owner>,
    epoch: u64,
    state: &mut State,
    model: &'static Model,
    operation: Operation,
    choice: Option<Choice>,
) -> Result<Value> {
    if state
        .jobs
        .get(model.id.as_str())
        .is_some_and(|j| j.running())
    {
        return Err(denied());
    }
    state.pending = None;
    let directory = Folder::open(owner.data_dir().ok_or_else(denied)?, false)?;
    let stamp = directory
        .as_ref()
        .map(|d| d.inspect(model))
        .transpose()?
        .flatten();
    let route = match (operation, choice) {
        (Operation::Download, Some(choice))
            if stamp
                .as_ref()
                .is_none_or(|s| !s.installed && s.bytes <= model.bytes) =>
        {
            if let Some(dir) = &directory {
                ensure_room(dir, state, model, stamp.as_ref())?;
            }
            Some(Arc::new(choice.download(owner)?))
        }
        (Operation::Verify, None)
            if stamp
                .as_ref()
                .is_some_and(|s| s.installed && s.bytes == model.bytes) =>
        {
            None
        }
        (Operation::Remove, None) if stamp.is_some() => None,
        _ => return Err(denied()),
    };
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    let id = Uuid::new_v4().to_string();
    let until = now_ms().checked_add(TTL).ok_or_else(denied)?;
    let reply = json!({"generation":owner.generation(),"reviewId":id,"expiresAtMs":until,"model":model,
        "operation":operation,"storage":storage(stamp.as_ref()),"receivedBytes":stamp.as_ref().map_or(0,|s|s.bytes),
        "route":route.as_ref().map(|r|&r.choice)});
    state.pending = Some(Review {
        id: id.clone(),
        epoch,
        until,
        model,
        operation,
        stamp,
        route,
    });
    let weak = Arc::downgrade(owner);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(TTL as u64)).await;
        if let Some(active) = weak.upgrade()
            && let Ok(mut state) = active.model_artifacts.0.lock()
            && state.pending.as_ref().is_some_and(|r| r.id == id)
        {
            state.pending = None;
        }
    });
    Ok(reply)
}

fn accept(owner: &Arc<Owner>, epoch: u64, state: &mut State, review: Review) -> Result<()> {
    let model = review.model;
    if review.epoch != epoch
        || now_ms() >= review.until
        || state
            .jobs
            .get(model.id.as_str())
            .is_some_and(|j| j.running())
    {
        return Err(denied());
    }
    if let Some(route) = &review.route {
        route.check()?;
    }
    let folder = Folder::open(
        owner.data_dir().ok_or_else(denied)?,
        review.operation == Operation::Download,
    )?
    .ok_or_else(denied)?;
    if folder.inspect(model)? != review.stamp {
        return Err(denied());
    }
    if let Some(route) = &review.route {
        ensure_room(&folder, state, model, review.stamp.as_ref())?;
        save(owner, epoch, &route.choice)?;
    }
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    if now_ms() >= review.until {
        return Err(denied());
    }
    if review.operation == Operation::Remove {
        folder.remove(model, review.stamp.as_ref().ok_or_else(denied)?)?;
        state.jobs.remove(model.id.as_str());
        return Ok(());
    }
    let job = Job::new(
        review.id,
        review.stamp.as_ref().map_or(0, |s| s.bytes),
        review.operation == Operation::Verify,
    );
    state.jobs.insert(model.id.as_str(), job.clone());
    Work {
        owner: owner.clone(),
        epoch,
        folder,
        model,
        stamp: review.stamp,
        job,
        route: review.route,
    }
    .start();
    Ok(())
}

fn handle(owner: &Arc<Owner>, epoch: u64, request: Request) -> Result<Value> {
    if !owner.is_primary_writer() || request.generation != owner.generation() {
        return Err(denied());
    }
    let mut state = owner.model_artifacts.0.lock().map_err(|_| denied())?;
    drop(owner.authority_guard(COMMAND, epoch)?);
    // Verify the writer profile on every action, including on Windows.
    drop(owner.store_guard()?);
    match request.action {
        Action::List {} => (),
        Action::Prepare {
            model_id,
            operation,
            route,
        } => {
            return prepare(
                owner,
                epoch,
                &mut state,
                catalog::find(&model_id)?,
                operation,
                route,
            );
        }
        Action::Decide {
            model_id,
            review_id,
            operation,
            confirmed,
        } => {
            if !state.pending.as_ref().is_some_and(|r| {
                r.id == review_id
                    && r.model.id == model_id
                    && r.epoch == epoch
                    && r.operation == operation
            }) {
                return Err(denied());
            }
            let review = state.pending.take().ok_or_else(denied)?;
            if confirmed {
                accept(owner, epoch, &mut state, review)?;
            }
        }
        Action::Cancel { model_id, job_id } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            let job = state.jobs.get(model_id.as_str()).ok_or_else(denied)?;
            if job.id != job_id || !job.stop() {
                return Err(denied());
            }
        }
    }
    let response = list(owner, &state)?;
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    Ok(response)
}

pub(crate) async fn execute(owner: Arc<Owner>, window: &str, request: Request) -> Result<Value> {
    if window != "main" {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    tauri::async_runtime::spawn_blocking(move || handle(&owner, epoch, request))
        .await
        .map_err(|_| denied())?
}
