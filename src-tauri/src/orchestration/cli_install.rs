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

#[cfg(target_os = "linux")]
#[path = "cli_linux.rs"]
mod linux;

#[cfg(any(windows, target_os = "macos", all(test, target_os = "linux")))]
#[path = "cli_desktop.rs"]
mod desktop;
#[cfg(any(windows, target_os = "macos"))]
use desktop as platform;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "cli_payload.rs"]
mod payload;

/// A discovery result alone is insufficient for releasing a managed path.
pub(super) fn runnable_cli(exe: &Path) -> Result<CliBinaryResolution, OrchestrationError> {
    let cli = resolve_managed_cli_binary(exe)?;
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    platform::inspect(&cli.path).map_err(|_| unavailable())?;
    Ok(cli)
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
    publish_user_shim(dir, target, || true)
}

fn publish_user_shim(
    dir: &Path,
    target: &Path,
    still_approved: impl Fn() -> bool,
) -> Result<PathBuf, OrchestrationError> {
    if !still_approved() {
        return Err(conflict());
    }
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
        if !still_approved() {
            return Err(conflict());
        }
        files::publish(&dir.join(RECEIPT), &receipt, false)?;
    }
    if !still_approved() {
        return Err(conflict());
    }
    files::publish(&path, script.as_bytes(), true)?;
    if !still_approved() {
        // Keep the ownership receipt for explicit repair. Never remove a
        // different shortcut if the file has changed since publication.
        files::remove(&path, script.as_bytes())?;
        return Err(conflict());
    }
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

// Describes the matching release. No executable is started or trusted by
// inspecting it. Authentication still requires the private IPC handshake.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedCli {
    ok: bool,
    protocol: &'static str,
    cli_pairing: String,
    os: &'static str,
    architecture: &'static str,
    agent_llm: bool,
}

impl ExpectedCli {
    fn release() -> Self {
        Self {
            ok: true,
            protocol: super::contract::ORCHESTRATION_PROTOCOL_V1,
            cli_pairing: super::ipc::cli_pairing(),
            os: std::env::consts::OS,
            architecture: std::env::consts::ARCH,
            agent_llm: cfg!(all(
                target_os = "linux",
                target_env = "gnu",
                any(target_arch = "x86_64", target_arch = "aarch64")
            )),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliReview {
    #[serde(skip_serializing_if = "Option::is_none")]
    execution_issue: Option<&'static str>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[serde(skip)]
    identity: Option<platform::Identity>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    artifact: Option<payload::Artifact>,
    compatibility: Option<ExpectedCli>,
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
        execution_issue: None,
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        identity: None,
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        artifact: None,
        compatibility: path.as_ref().map(|_| ExpectedCli::release()),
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
    let snapshot = || {
        let cli = resolve_managed_cli_binary(&exe).ok();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let Some(observed) = platform::observation(&exe, cli.as_ref()) {
            return platform::review(&dir, cli.as_ref(), service.generation(), epoch, observed);
        }
        review(&dir, cli.as_ref(), service.generation(), epoch)
    };
    let current = snapshot();
    if action == "inspect" && revision.is_none() {
        return Ok(current);
    }
    if revision != Some(current.revision.as_str()) {
        return Err(conflict());
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if action == "fingerprint" {
        // The read can outlive this approval. Never hold the Vault gate
        // during file I/O, and never recapture a newer generation.
        drop(_gate);
        return payload::measure(
            current,
            || service.authority_guard(COMMAND, epoch),
            snapshot,
        );
    }
    match (action, current.state) {
        ("install", "available") => {
            let target = current.path.as_deref().ok_or_else(unavailable)?;
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            publish_user_shim(&dir, target, || {
                current
                    .identity
                    .as_ref()
                    .is_some_and(|identity| platform::inspect(target).as_ref() == Ok(identity))
            })?;
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            install_user_shim(&dir, target)?;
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
    fn r1161_review_exposes_only_the_expected_public_release_fields_for_a_sibling() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().canonicalize().unwrap();
        let dir = app.join("private-profile");
        let cli = CliBinaryResolution {
            path: app.join("companion"),
            core_version: "untrusted".into(),
            is_bundled_sibling: true,
            appimage_ephemeral_mount: false,
        };
        let show = |cli| serde_json::to_value(review(&dir, cli, "secret-generation", 33)).unwrap();
        assert!(show(None)["compatibility"].is_null());
        let result = show(Some(&cli));
        assert_eq!(result["state"], "available");
        assert_eq!(
            result["compatibility"],
            serde_json::json!({
                "ok": true,
                "protocol": "taomni.orchestration.contract.v1",
                "cliPairing": super::super::ipc::cli_pairing(),
                "os": std::env::consts::OS,
                "architecture": std::env::consts::ARCH,
                "agentLlm": cfg!(all(target_os="linux", target_env="gnu", any(target_arch="aarch64", target_arch="x86_64"))),
            })
        );
        assert!(!dir.exists());
    }

    #[test]
    fn r1161_expected_release_uses_the_current_schema_version_and_line_order() {
        let wire =
            include_str!("../../../contracts/orchestration.v1.schema.json").replace("\r\n", "\n");
        let schema: serde_json::Value = serde_json::from_str(&wire).unwrap();
        let digest = hex::encode(Sha256::digest(wire.as_bytes()));
        let expected = ExpectedCli::release();
        let report = serde_json::to_string(&expected).unwrap();
        assert_eq!(expected.protocol, schema["protocol"].as_str().unwrap());
        assert_eq!(
            expected.cli_pairing,
            format!("pair:{}:{}", env!("CARGO_PKG_VERSION"), digest)
        );
        assert!(report.starts_with(
            r#"{"ok":true,"protocol":"taomni.orchestration.contract.v1","cliPairing":"pair:"#
        ));
        assert!(report.ends_with(if expected.agent_llm {
            r#""agentLlm":true}"#
        } else {
            r#""agentLlm":false}"#
        }));
        assert!(report.len() < 512 && report.is_ascii());
    }

    #[test]
    #[ignore = "Hosted only. Requires the matching compiled companion for this target."]
    fn hosted_cli_release_line_matches_core_without_a_profile_or_stdin() {
        let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").expect("hosted CLI"));
        assert!(cli.is_absolute() && cli.symlink_metadata().unwrap().is_file());
        let temp = tempfile::tempdir().unwrap();
        let call = |args: &[&str]| {
            std::process::Command::new(&cli)
                .arg("orchestration")
                .arg("compatibility")
                .args(args)
                .current_dir(temp.path())
                .env("HOME", temp.path())
                .env("XDG_CONFIG_HOME", temp.path())
                .env("XDG_DATA_HOME", temp.path())
                .env("XDG_RUNTIME_DIR", temp.path())
                .env("APPDATA", temp.path())
                .env("LOCALAPPDATA", temp.path())
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap()
        };
        let result = call(&["--json"]);
        assert!(result.status.success() && result.stderr.is_empty());
        let mut expected = serde_json::to_vec(&ExpectedCli::release()).unwrap();
        expected.push(b'\n');
        assert_eq!(result.stdout, expected);
        for args in [
            &["--json", "--lease-stdin"][..],
            &["--json", "--profile-dir", "private-profile"],
            &["--json", "--json"],
            &[],
        ] {
            let result = call(args);
            assert_eq!(result.status.code(), Some(2));
            let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(
                response,
                serde_json::json!({
                    "ok":false, "error":{"code":"INVALID_INPUT","messageKey":"cli.usage"}
                })
            );
            assert!(result.stderr.is_empty());
        }
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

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
