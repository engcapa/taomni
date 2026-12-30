//! A checkout's configuration is a request, never permission to read a
//! project-local file. Only an explicit owner selection reaches launch.
use super::{ErrorCode, OrchestrationError, WorktreeConfig, parse_and_validate_worktree_config};
use crate::orchestration::{
    contract::AuthenticatedPrincipal, dispatch_cmd::DispatchHostContext, store::OrchestrationStore,
};
use serde_json::Value;
use std::path::Path;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.invalidApprovedScope",
    )
}

fn changed() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

const CONFIG: &str = ".taomni/worktree.json";

/// Even without an input request, never follow a checkout's configuration
/// symlink or read an unbounded special file during provisioning.
pub(super) fn configuration(root: &Path) -> Result<Option<(WorktreeConfig, String)>> {
    use crate::plugin::data_contract::{require_directory, require_file};
    use std::io::{ErrorKind, Read};
    let dir = root.join(".taomni");
    let file = root.join(CONFIG);
    for (path, directory) in [(&dir, true), (&file, false)] {
        match path.symlink_metadata() {
            Ok(_) if directory => require_directory(path).map_err(|_| denied())?,
            Ok(meta) if meta.len() <= 65536 => require_file(&meta).map_err(|_| denied())?,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            _ => return Err(denied()),
        }
    }
    let mut raw = String::new();
    let input = crate::orchestration::picker_input::input(root, &file).map_err(|_| denied())?;
    input
        .file
        .take(65537)
        .read_to_string(&mut raw)
        .map_err(|_| denied())?;
    parse_and_validate_worktree_config(&raw).map(Some)
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
pub(in crate::orchestration) mod public;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Request, execute};
#[cfg(target_os = "linux")]
pub(in crate::orchestration) use linux::{Reviews, prepare};

pub(in crate::orchestration) fn approve(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    host: &DispatchHostContext,
    now: i64,
) -> Result<Option<Value>> {
    let Some(decision) = params.get("worktreeInput") else {
        return Ok(None);
    };
    #[cfg(target_os = "linux")]
    return linux::approve(store, principal, params, decision, host, now).map(Some);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (decision, store, principal, host, now);
        Err(denied())
    }
}

pub(super) fn copied(
    s: &OrchestrationStore,
    id: &str,
    repo: &Path,
    checkout: &Path,
    config: Option<&str>,
    ignored: &[u8],
) -> Result<bool> {
    #[cfg(target_os = "linux")]
    return linux::copied(s, id, repo, checkout, config, ignored);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (s, id, repo, checkout, config);
        Ok(ignored.is_empty())
    }
}
