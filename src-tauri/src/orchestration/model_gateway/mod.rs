//! One approved HTTPS request at a time from a signed, read-only worker.
//! The listener and its in-flight connections belong to ActorProcess.
use super::{
    billing_admission,
    contract::{ErrorCode, OrchestrationError},
    launch_admission, provider_home,
    provider_private::private_directory,
    service::OrchestrationService,
    store::now_ms,
};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{net::UnixListener, process::Command, task::JoinSet};
use tokio_util::sync::CancellationToken;

mod access;
mod contract;
mod deepseek;
pub(in crate::orchestration) mod gemini;
pub(super) mod limits;
mod measurement;
mod owner_events;
mod relay;
mod responses;
mod review;
mod route;
mod streamed;
pub(super) use contract::{
    Manifest, fingerprint, fingerprint_matching, fingerprint_while, same_program,
};
pub(super) use review::Reviews;
pub(super) use review::dialog::{Context as GeminiContext, check_plan as check_gemini_plan};
pub(crate) use review::{Decision, execute};

pub(crate) const COMMAND: &str = "orchestration_model_review";
type Result<T> = std::result::Result<T, OrchestrationError>;
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.modelRequestDenied",
    )
}

pub(super) fn reserved_slot(slot: Option<&str>) -> bool {
    slot.is_some_and(|s| s.starts_with("broker-"))
}

pub(super) struct Plan {
    cli: PathBuf,
    program: PathBuf,
    manifest: Manifest,
}

pub(super) fn plan(
    profile: &Path,
    dispatch: &str,
    provider: &str,
    program: &Path,
    cli: Option<&Path>,
    root: &Path,
    read_only: bool,
) -> Result<Option<Plan>> {
    let Some(slot) = billing_admission::launch_slot(dispatch)?.filter(|s| reserved_slot(Some(s)))
    else {
        return Ok(None);
    };
    let cli = cli.ok_or_else(denied)?;
    let mounts = Path::new("/run/taomni");
    if !read_only
        || !billing_admission::attested_launch(dispatch)
        || [cli, program, root, profile]
            .iter()
            .any(|p| p.starts_with(mounts) || mounts.starts_with(p))
    {
        return Err(denied());
    }
    let manifest = provider_home::manifest(profile, provider, &slot, dispatch)?;
    manifest.matches_executables(cli, program)?;
    Ok(Some(Plan {
        cli: cli.to_owned(),
        program: program.to_owned(),
        manifest,
    }))
}

pub(super) struct Guard {
    stop: CancellationToken,
    dir: tempfile::TempDir,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Bound {
    service: Weak<OrchestrationService>,
    epoch: u64,
    run: String,
    task: String,
    dispatch: String,
    lease: PathBuf,
    manifest: Manifest,
    stop: CancellationToken,
}

impl Plan {
    pub(super) fn start(
        &self,
        dispatch: &str,
        run: &str,
        task: &str,
        lease: &Path,
    ) -> Result<Guard> {
        let (service, epoch) = launch_admission::model_owner()?;
        let owner = service.upgrade().ok_or_else(denied)?;
        let _auth = owner.authority_guard(COMMAND, epoch)?;
        let stop = owner.model_reviews.child()?;
        drop(_auth);
        let dir = tempfile::Builder::new()
            .prefix(".taomni-model-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(|_| denied())?;
        private_directory(dir.path())?;
        let path = dir.path().join("model.sock");
        let listener = UnixListener::bind(&path).map_err(|_| denied())?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| denied())?;
        let state = Arc::new(Bound {
            service,
            epoch,
            run: run.into(),
            task: task.into(),
            dispatch: dispatch.into(),
            lease: lease.to_owned(),
            manifest: self.manifest.clone(),
            stop: stop.clone(),
        });
        tokio::spawn(listen(listener, state));
        Ok(Guard { stop, dir })
    }

    pub(super) fn attach(&self, cmd: &mut Command, guard: &Guard) {
        cmd.arg("--ro-bind")
            .arg(guard.dir.path().join("model.sock"))
            .arg("/run/taomni/model.sock")
            .arg("--ro-bind")
            .arg(&self.program)
            .arg("/run/taomni/provider")
            .arg("--")
            .arg(&self.cli)
            .arg("--taomni-model-bridge-v1")
            .arg(self.manifest.provider())
            .arg(&self.manifest.model)
            .arg(self.manifest.max_output_tokens.to_string())
            .arg(&self.manifest.worker_sha256);
    }
}

async fn listen(listener: UnixListener, state: Arc<Bound>) {
    use hyper::{server::conn::http1, service::service_fn};
    use hyper_util::rt::{TokioIo, TokioTimer};
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _=state.stop.cancelled()=>break,
            _=connections.join_next(),if !connections.is_empty()=>{},
            accepted=listener.accept(),if connections.len()<4=>{
                let Ok((stream,_))=accepted else{break};
                if !stream.peer_cred().is_ok_and(|peer|peer.uid()==unsafe{libc::geteuid()}){continue;}
                let worker=state.clone();
                connections.spawn(async move{
                    let handler=service_fn(move |req|relay::handle(worker.clone(),req));
                    let mut builder=http1::Builder::new();
                    builder.keep_alive(false).max_headers(64).max_buf_size(32*1024)
                        .timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(5));
                    let connection=builder.serve_connection(TokioIo::new(stream),handler);
                    let _=tokio::time::timeout(Duration::from_secs(240),connection).await;
                });
            }
        }
    }
    state.stop.cancel();
    connections.shutdown().await;
}

#[cfg(test)]
mod tests;
