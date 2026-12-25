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
    if !candidate.is_file() {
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

/// Install an optional user-level shim pointing to an absolute, non-ephemeral `taomni-cli` path.
/// Refuses to overwrite an existing non-Taomni binary or point to a temporary AppImage mount (§11.1).
pub fn install_user_shim(
    shim_dir: &Path,
    target_cli: &Path,
) -> Result<PathBuf, OrchestrationError> {
    let target_str = target_cli.to_string_lossy();
    if !target_cli.is_absolute()
        || !target_cli.is_file()
        || target_str.contains("/.mount_")
        || target_str.starts_with("/tmp/.mount_")
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.unsafeCliShimTarget",
        ));
    }
    std::fs::create_dir_all(shim_dir).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.shimDirFailed",
        )
    })?;
    let shim_path = shim_dir.join(if cfg!(windows) {
        "taomni-cli.cmd"
    } else {
        "taomni-cli"
    });
    if shim_path.exists() {
        let existing = std::fs::read_to_string(&shim_path).unwrap_or_default();
        if !existing.contains(SHIM_OWNERSHIP_MARKER) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.foreignCliBinaryExists",
            ));
        }
    }
    let script = if cfg!(windows) {
        format!("@echo off\r\nrem {SHIM_OWNERSHIP_MARKER}\r\n\"{target_str}\" %*\r\n")
    } else {
        format!("#!/bin/sh\n{SHIM_OWNERSHIP_MARKER}\nexec \"{target_str}\" \"$@\"\n")
    };
    std::fs::write(&shim_path, script).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.shimWriteFailed",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&shim_path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(shim_path)
}

/// Remove a user-level shim ONLY if it bears Taomni's ownership marker; preserves user-owned binaries!
pub fn uninstall_user_shim(shim_path: &Path) -> Result<bool, OrchestrationError> {
    if !shim_path.exists() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(shim_path).unwrap_or_default();
    if !content.contains(SHIM_OWNERSHIP_MARKER) {
        return Ok(false);
    }
    std::fs::remove_file(shim_path).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.shimRemoveFailed",
        )
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_cli_resolution_and_ownership_guarded_shim_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("app");
        let shim_dir = dir.path().join("bin");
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
        let mount_dir = dir.path().join(".mount_TaomniXYZ");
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
        std::fs::write(&shim, "#!/bin/sh\necho user-owned-tool\n").unwrap();
        assert_eq!(
            install_user_shim(&shim_dir, &fake_cli).unwrap_err().code,
            ErrorCode::Conflict
        );
        assert!(!uninstall_user_shim(&shim).unwrap());
        assert!(shim.is_file());
    }
}
