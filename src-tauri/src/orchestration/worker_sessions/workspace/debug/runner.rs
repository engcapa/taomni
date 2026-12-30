//! GDB and the selected source are never connected to a host workspace,
//! the network, a user terminal or an existing desktop debug session.
use super::super::{
    COMMAND, TIMEOUT_MS,
    runner::{isolated, sealed, status},
};
use super::{Failure, LAUNCH, Projection, Review, session};
use crate::orchestration::{
    controlled_exec::check_linux_isolation, linux_sandbox, policy::CapabilityLevel,
};
use Failure::{Failed, Revoked, Unconfirmed};
use std::{
    fs::File,
    os::{fd::AsRawFd, unix::net::UnixStream},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, time::timeout};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, Failure>;

fn prepare(review: &Review, stop: &CancellationToken) -> Result<Vec<(String, File)>> {
    let live = || review.live_debug(stop).is_ok();
    if !live() {
        return Err(Revoked);
    }
    let isolation = check_linux_isolation(&live);
    if isolation.filesystem_sandbox != CapabilityLevel::Supported
        || isolation.network_isolation != CapabilityLevel::Supported
    {
        return Err(Failed);
    }
    let plan = review.debug_sample().map_err(|_| Revoked)?;
    let source = plan.file.bytes().map_err(|_| Revoked)?;
    if !live() {
        return Err(Revoked);
    }
    Ok(vec![
        (
            "/review/source.c".to_owned(),
            sealed(&source).map_err(|_| Failed)?,
        ),
        (
            "/review/launch.py".to_owned(),
            sealed(LAUNCH).map_err(|_| Failed)?,
        ),
    ])
}

pub(in crate::orchestration::worker_sessions) async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    let pre = review.clone();
    let signal = stop.clone();
    let sources = tokio::task::spawn_blocking(move || prepare(&pre, &signal))
        .await
        .map_err(|_| Failed)??;
    let plan = review.debug_sample().map_err(|_| Revoked)?;
    let op = review.live_debug(&stop).map_err(|_| Revoked)?;
    let (reader, writer) = UnixStream::pair().map_err(|_| Failed)?;
    if writer.as_raw_fd() <= 2 || sources.iter().any(|(_, file)| file.as_raw_fd() <= 2) {
        return Err(Failed);
    }
    reader.set_nonblocking(true).map_err(|_| Failed)?;
    let reader = tokio::net::UnixStream::from_std(reader).map_err(|_| Failed)?;
    let mut cmd = isolated(
        std::path::Path::new(linux_sandbox::BWRAP),
        &sources,
        writer.as_raw_fd(),
        "/review",
    );
    cmd.args(["/usr/bin/python3", "-I", "-S", "-B", "/review/launch.py"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = {
        let owner = review.owner.upgrade().ok_or(Revoked)?;
        let store = owner.store_guard().map_err(|_| Revoked)?;
        review.verify(&owner, &store).map_err(|_| Revoked)?;
        op.verify_bound_receipt(&store, false)
            .map_err(|_| Revoked)?;
        let _gate = owner
            .authority_guard(COMMAND, review.access.vault)
            .map_err(|_| Revoked)?;
        owner
            .with_owner_subscription(plan.subscriber(), || {
                if stop.is_cancelled() {
                    return Err(super::denied());
                }
                plan.recheck()?;
                Ok(cmd.spawn())
            })
            .map_err(|_| Revoked)?
            .map_err(|_| Failed)?
    };
    drop(writer);
    drop(sources);
    drop(cmd);
    let write = child.stdin.take().ok_or(Unconfirmed)?;
    let read = child.stdout.take().ok_or(Unconfirmed)?;
    let mut report = Vec::new();
    let mut reader = reader.take(4097);
    let control = || review.live_debug(&stop).map(|_| ()).map_err(|_| Revoked);
    let complete = async {
        let (exit, record, observation) = tokio::join!(
            child.wait(),
            reader.read_to_end(&mut report),
            session::trace_steps(read, write, &plan.sample, &plan.following, control)
        );
        record.map_err(|_| Unconfirmed)?;
        let code = status(&report, exit.map_err(|_| Unconfirmed)?.code())?;
        if code != 0 {
            return Err(Failed);
        }
        let values = observation?;
        control()?;
        plan.recheck().map_err(|_| Revoked)?;
        plan.projection(&review, values).map_err(|_| Revoked)
    };
    let result = tokio::select! {
        biased;
        _=stop.cancelled()=>None,
        _=tokio::time::sleep(Duration::from_millis(TIMEOUT_MS))=>None,
        result=complete=>Some(result),
    };
    if let Some(result) = result {
        return result;
    }
    // A killed launcher cannot prove a successful inferior exit. Always
    // reap the owned launcher and withhold any partial observation.
    let _ = child.start_kill();
    let _ = timeout(Duration::from_secs(2), child.wait()).await;
    Err(Unconfirmed)
}
