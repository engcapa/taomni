//! Bundled `taomni-cli` absolute-path discovery and ownership-verified user PATH shim (§11.1 / TASK-15).
//!
//! - Managed orchestration calls ALWAYS resolve the bundled sibling binary by absolute path
//!   next to `std::env::current_exe()` (never searching repo trees or arbitrary PATH).
//! - Optional user PATH shim refuses temporary AppImage mounts (`/tmp/.mount_*`) and stamps an
//!   explicit ownership marker so uninstall NEVER deletes user-owned binaries or unrelated PATH items.

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SHIM_OWNERSHIP_MARKER: &str = "# taomni-managed-cli-shim";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CliBinaryResolution {
    pub path: PathBuf,
    pub core_version: String,
    pub is_bundled_sibling: bool,
    pub appimage_ephemeral_mount: bool,
}

/// Resolve the managed `taomni-cli` binary strictly relative to the running Core executable (§11.1).
pub fn resolve_managed_cli_binary(
    current_exe: &Path,
) -> Result<CliBinaryResolution, OrchestrationError> {
    let dir = current_exe.parent().ok_or_else(|| {
        OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.cliBinaryNotFound",
        )
    })?;
    let bin_name = if cfg!(windows) {
        "taomni-cli.exe"
    } else {
        "taomni-cli"
    };
    let candidate = dir.join(bin_name);
    if !candidate.is_absolute()
        || candidate.to_str().is_none()
        || !candidate.symlink_metadata().is_ok_and(|m| m.is_file())
    {
        return Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.cliBinaryNotFound",
        ));
    }
    let path_str = candidate.to_string_lossy();
    let ephemeral = path_str.contains("/.mount_") || path_str.starts_with("/tmp/.mount_");
    Ok(CliBinaryResolution {
        path: candidate,
        core_version: env!("CARGO_PKG_VERSION").to_string(),
        is_bundled_sibling: true,
        appimage_ephemeral_mount: ephemeral,
    })
}

#[path = "cli_shim_files.rs"]
mod files;

use super::service::OrchestrationService;
use sha2::{Digest, Sha256};

const SHIM: &str = if cfg!(windows) {
    "taomni-cli.cmd"
} else {
    "taomni-cli"
};
const RECEIPT: &str = ".taomni-cli-owner.json";
pub(crate) const COMMAND: &str = "orchestration_cli";

fn conflict() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.foreignCliBinaryExists",
    )
}

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.cliBinaryNotFound",
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    id: uuid::Uuid,
    target: PathBuf,
}

impl Owner {
    fn script(&self) -> Result<String, OrchestrationError> {
        let target = self.target.to_str().ok_or_else(conflict)?;
        if !self.target.is_absolute()
            || target.contains("/.mount_")
            || target.chars().any(char::is_control)
            || self.target.file_name().and_then(|n| n.to_str())
                != Some(if cfg!(windows) {
                    "taomni-cli.exe"
                } else {
                    "taomni-cli"
                })
        {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.unsafeCliShimTarget",
            ));
        }
        let stamp = format!("{SHIM_OWNERSHIP_MARKER} {}", self.id);
        #[cfg(windows)]
        {
            if target.contains(['"', '%', '!']) {
                return Err(conflict());
            }
            Ok(format!(
                "@echo off\r\nrem {stamp}\r\nchcp 65001 >nul\r\n\"{target}\" %*\r\n"
            ))
        }
        #[cfg(unix)]
        {
            let escaped = target.replace('\'', "'\\''");
            Ok(format!("#!/bin/sh\n{stamp}\nexec '{escaped}' \"$@\"\n"))
        }
    }
}

struct Ownership {
    receipt: Vec<u8>,
    owner: Owner,
    installed: bool,
}

fn inspect(dir: &Path) -> Result<Option<Ownership>, OrchestrationError> {
    let script = files::read(&dir.join(SHIM))?;
    let Some(receipt) = files::read(&dir.join(RECEIPT))? else {
        return if script.is_some() {
            Err(conflict())
        } else {
            Ok(None)
        };
    };
    let owner: Owner = serde_json::from_slice(&receipt).map_err(|_| conflict())?;
    let expected = owner.script()?;
    if script.as_deref().is_some_and(|v| v != expected.as_bytes()) {
        return Err(conflict());
    }
    Ok(Some(Ownership {
        receipt,
        owner,
        installed: script.is_some(),
    }))
}

pub fn install_user_shim(dir: &Path, target: &Path) -> Result<PathBuf, OrchestrationError> {
    let path = dir.join(SHIM);
    if !dir.is_absolute() || target == path || !target.symlink_metadata().is_ok_and(|m| m.is_file())
    {
        return Err(conflict());
    }
    let owner = Owner {
        id: uuid::Uuid::new_v4(),
        target: target.to_path_buf(),
    };
    let mut script = owner.script()?;
    files::prepare(dir)?;
    if let Some(old) = inspect(dir)? {
        if old.owner.target != target {
            return Err(conflict());
        }
        if old.installed {
            return Ok(path);
        }
        script = old.owner.script()?;
    } else {
        let receipt = serde_json::to_vec(&owner).map_err(|_| conflict())?;
        files::publish(&dir.join(RECEIPT), &receipt, false)?;
    }
    files::publish(&path, script.as_bytes(), true)?;
    Ok(path)
}

pub fn uninstall_user_shim(path: &Path) -> Result<bool, OrchestrationError> {
    let dir = path.parent().ok_or_else(conflict)?;
    if !dir.is_absolute() || path != dir.join(SHIM) {
        return Ok(false);
    }
    let Ok(Some(old)) = inspect(dir) else {
        return Ok(false);
    };
    if old.installed {
        files::remove(path, old.owner.script()?.as_bytes())?;
    }
    files::remove(&dir.join(RECEIPT), &old.receipt)?;
    Ok(true)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliReview {
    path: Option<PathBuf>,
    shim: PathBuf,
    state: &'static str,
    revision: String,
}

fn review(
    dir: &Path,
    cli: Option<&CliBinaryResolution>,
    generation: &str,
    epoch: u64,
) -> CliReview {
    let path = cli.map(|c| c.path.clone());
    let owned = inspect(dir);
    let state = match &owned {
        Err(_) => "foreign",
        Ok(Some(old)) if old.installed && path.as_ref() == Some(&old.owner.target) => "installed",
        Ok(Some(_)) => "stale",
        Ok(None) if cli.is_some_and(|v| v.appimage_ephemeral_mount) => "temporary",
        Ok(None) if path.is_some() => "available",
        _ => "missing",
    };
    let shim = dir.join(SHIM);
    let id = owned.ok().flatten().map(|o| o.owner.id);
    let revision = hex::encode(Sha256::digest(format!(
        "{generation:?}/{epoch}/{path:?}/{shim:?}/{id:?}/{state}"
    )));
    CliReview {
        path,
        shim,
        state,
        revision,
    }
}

/// Dedicated desktop command. The renderer supplies no installation paths.
pub(crate) fn manage(
    service: &OrchestrationService,
    epoch: u64,
    action: &str,
    revision: Option<&str>,
) -> Result<CliReview, OrchestrationError> {
    if !service.has_writer_lease() {
        return Err(unavailable());
    }
    let _gate = service.authority_guard(COMMAND, epoch)?;
    let dir = service.data_dir().ok_or_else(unavailable)?.join("cli-bin");
    let exe = std::env::current_exe().map_err(|_| unavailable())?;
    let cli = resolve_managed_cli_binary(&exe).ok();
    let snapshot = || review(&dir, cli.as_ref(), service.generation(), epoch);
    let current = snapshot();
    if action == "inspect" && revision.is_none() {
        return Ok(current);
    }
    if revision != Some(current.revision.as_str()) {
        return Err(conflict());
    }
    match (action, current.state) {
        ("install", "available") => {
            install_user_shim(&dir, current.path.as_deref().ok_or_else(unavailable)?)?;
        }
        ("remove", "installed" | "stale") if uninstall_user_shim(&current.shim)? => {}
        _ => return Err(conflict()),
    }
    let done = snapshot();
    if (action == "install" && done.state != "installed")
        || (action == "remove" && !matches!(done.state, "available" | "missing" | "temporary"))
    {
        return Err(conflict());
    }
    Ok(done)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn r64_quote_cli_path_and_refuse_control_characters() {
        let mut owner = Owner {
            id: uuid::Uuid::nil(),
            target: "/tmp/a'b $c/taomni-cli".into(),
        };
        assert!(
            owner
                .script()
                .unwrap()
                .contains(r#"exec '/tmp/a'\''b $c/taomni-cli' "$@""#)
        );
        owner.target = "/tmp/a\n/taomni-cli".into();
        assert!(owner.script().is_err());
    }

    #[test]
    fn bundled_cli_resolution_and_ownership_guarded_shim_lifecycle() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let app_dir = base.join("app");
        let shim_dir = base.join("bin");
        std::fs::create_dir_all(&app_dir).unwrap();
        let fake_core = app_dir.join("taomni");
        let fake_cli = app_dir.join(if cfg!(windows) {
            "taomni-cli.exe"
        } else {
            "taomni-cli"
        });
        std::fs::write(&fake_core, b"core").unwrap();
        std::fs::write(&fake_cli, b"cli").unwrap();

        let res = resolve_managed_cli_binary(&fake_core).unwrap();
        assert_eq!(res.path, fake_cli);
        assert!(res.is_bundled_sibling);
        assert!(!res.appimage_ephemeral_mount);

        // AppImage mount target refused for persistent shim.
        let mount_dir = base.join(".mount_TaomniXYZ");
        std::fs::create_dir_all(&mount_dir).unwrap();
        let mount_cli = mount_dir.join("taomni-cli");
        std::fs::write(&mount_cli, b"cli").unwrap();
        assert_eq!(
            install_user_shim(&shim_dir, &mount_cli).unwrap_err().code,
            ErrorCode::InvalidInput
        );

        // Install owned shim -> upgrade/reinstall succeeds -> uninstall removes owned shim.
        let shim = install_user_shim(&shim_dir, &fake_cli).unwrap();
        assert!(shim.is_file());
        assert_eq!(install_user_shim(&shim_dir, &fake_cli).unwrap(), shim);
        assert!(uninstall_user_shim(&shim).unwrap());
        assert!(!shim.exists());

        // Foreign user binary with same name is NEVER overwritten or deleted!
        std::fs::write(
            &shim,
            format!("#!/bin/sh\n{SHIM_OWNERSHIP_MARKER}\necho user-owned-tool\n"),
        )
        .unwrap();
        assert_eq!(
            install_user_shim(&shim_dir, &fake_cli).unwrap_err().code,
            ErrorCode::Conflict
        );
        assert!(!uninstall_user_shim(&shim).unwrap());
        assert!(shim.is_file());
    }
}
