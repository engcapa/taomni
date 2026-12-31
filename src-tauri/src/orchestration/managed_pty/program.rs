//! Owner-only, point-in-time identity check. The request has no task,
//! terminal or path input and cannot create a session or approve a plan.
use super::{COMMAND, OrchestrationService, Request, Result, denied, execute, pty_catalog};
use crate::orchestration::{
    OrchestrationClient,
    model_gateway::{fingerprint_matching, same_program},
    supervisor::OrchestrationSupervisor,
    supervisor_actors::managed_cli,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    os::unix::fs::MetadataExt,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Decision {
    Session(Request),
    Verify(Check),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Check {
    generation: String,
    subscription_id: String,
    verify_program: Program,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Program {
    id: String,
    peer_ref: String,
    version: String,
}

pub(crate) fn decide(
    client: &OrchestrationClient,
    label: &str,
    epoch: u64,
    request: Decision,
) -> Result<Value> {
    match request {
        Decision::Session(frame) => execute(client.service(), label, epoch, frame),
        Decision::Verify(check) => {
            let runtime = client.active_supervisor().ok_or_else(denied)?;
            inspect(client.service(), label, epoch, check, &runtime, || {
                client
                    .active_supervisor()
                    .is_some_and(|active| Arc::ptr_eq(&active, &runtime))
            })
        }
    }
}

impl Program {
    fn selected(&self) -> Result<pty_catalog::Preset> {
        if self.id.len() > 96 || self.version.len() > 96 || self.peer_ref.len() != 64 {
            return Err(denied());
        }
        let selected = pty_catalog::target(&format!("pty:{}", self.id))?;
        if selected.binding() != self.peer_ref || selected.version != self.version {
            return Err(denied());
        }
        Ok(selected)
    }
}

fn inspect(
    owner: &Arc<OrchestrationService>,
    label: &str,
    epoch: u64,
    check: Check,
    runtime: &OrchestrationSupervisor,
    active: impl Fn() -> bool,
) -> Result<Value> {
    if label != "main"
        || !runtime.managed
        || !Arc::ptr_eq(&runtime.service, owner)
        || check.generation != owner.generation()
    {
        return Err(denied());
    }
    // Bound simultaneous work. Never hold the writer, subscription map or
    // Vault gate across a file read, even when input is on a slow disk.
    let _slot = owner
        .pty_sessions
        .checking
        .try_lock()
        .map_err(|_| denied())?;
    let start = Instant::now();
    let current = || {
        if start.elapsed() > Duration::from_secs(60)
            || !active()
            || !owner.is_primary_writer()
            || owner.is_read_only()
        {
            return Err(denied());
        }
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        owner.with_owner_subscription(&check.subscription_id, || Ok(()))
    };
    current()?;
    let program = &check.verify_program;
    let selected = program.selected()?;
    let profile = owner.data_dir().ok_or_else(denied)?;
    let cli = managed_cli(&runtime.config);
    let status = compare(&selected, profile, cli.as_deref(), current);
    current()?;
    program.selected()?;
    if managed_cli(&runtime.config) != cli {
        return Err(denied());
    }
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    owner.with_owner_subscription(&check.subscription_id, || {
        Ok(json!({
            "generation":check.generation, "subscriptionId":check.subscription_id,
            "id":program.id, "peerRef":program.peer_ref, "version":program.version,
            "status":status
        }))
    })
}

fn compare(
    selected: &pty_catalog::Preset,
    profile: &Path,
    cli: Option<&Path>,
    current: impl Fn() -> Result<()>,
) -> &'static str {
    let worker = &selected.executable;
    let Ok((digest, identity)) = fingerprint_outside(worker, profile, &current) else {
        return "workerMismatch";
    };
    if digest != selected.worker_sha256 {
        return "workerMismatch";
    }
    let Some(cli) = cli else {
        return "cliMismatch";
    };
    if cli == worker {
        return "cliMismatch";
    }
    let Ok((digest, other)) = fingerprint_outside(cli, profile, &current) else {
        return "cliMismatch";
    };
    if digest != selected.cli_sha256 || same_program(cli, &other).is_err() {
        return "cliMismatch";
    }
    if same_program(worker, &identity).is_err()
        || worker.canonicalize().as_ref().ok() != Some(worker)
    {
        return "workerMismatch";
    }
    "matched"
}

fn fingerprint_outside(
    path: &Path,
    profile: &Path,
    current: impl Fn() -> Result<()>,
) -> Result<(String, std::fs::Metadata)> {
    if path.starts_with(profile) {
        return Err(denied());
    }
    fingerprint_matching(path, current, |file| file.nlink() == 1)
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
