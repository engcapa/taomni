//! Trusted host Git execution environment for a mobile clone job.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Resolve Git and its helper search path from host installation directories,
/// never from the repository, caller or inherited arbitrary PATH.
#[cfg(unix)]
fn git_install() -> Option<(PathBuf, std::ffi::OsString, Option<PathBuf>)> {
    use std::os::unix::fs::MetadataExt;
    let trusted = |path: &Path| {
        path.ancestors()
            .all(|p| fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0))
    };
    let dirs: Vec<PathBuf> = ["/usr/bin", "/bin", "/usr/local/bin"]
        .iter()
        .filter_map(|path| Path::new(path).canonicalize().ok())
        .filter(|path| trusted(path))
        .collect();
    let git = dirs.iter().find_map(|p| {
        let git = p.join("git").canonicalize().ok()?;
        let meta = fs::metadata(&git).ok()?;
        (meta.is_file() && meta.mode() & 0o111 != 0 && trusted(&git)).then_some(git)
    })?;
    Some((git, std::env::join_paths(dirs).ok()?, None))
}

#[cfg(windows)]
fn git_install() -> Option<(PathBuf, std::ffi::OsString, Option<PathBuf>)> {
    use std::os::windows::fs::MetadataExt;
    let system = PathBuf::from(std::env::var_os("SystemRoot")?)
        .canonicalize()
        .ok()?;
    if !system.is_absolute() {
        return None;
    }
    for variable in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        let Some(root) = std::env::var_os(variable)
            .map(PathBuf::from)
            .and_then(|p| p.canonicalize().ok())
            .filter(|p| p.is_absolute())
        else {
            continue;
        };
        for arch in ["mingw64", "mingw32", "clangarm64"] {
            let install = root.join("Git");
            let candidate = install.join(arch).join("bin").join("git.exe");
            let Ok(git) = candidate.canonicalize() else {
                continue;
            };
            let Ok(meta) = git.metadata() else {
                continue;
            };
            if git != candidate || !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            let dirs = [
                install.join(arch).join("bin"),
                install.join("usr").join("bin"),
                system.join("System32"),
            ];
            if dirs
                .iter()
                .any(|p| p.canonicalize().ok().as_ref() != Some(p))
            {
                continue;
            }
            return Some((git, std::env::join_paths(dirs).ok()?, Some(system)));
        }
    }
    None
}

pub(super) fn build_command(
    home: &Path,
    staged: &Path,
    source: &str,
    proxy: Option<&str>,
) -> Option<Command> {
    let (git, path, windows_root) = git_install()?;
    let mut cmd = Command::new(git);
    let https = source.starts_with("https://");
    cmd.env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("PATH", path)
        .env("TMP", home)
        .env("TEMP", home)
        .env("TMPDIR", home)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", home.join("no-config"))
        .env("GIT_TEMPLATE_DIR", home)
        .env("GIT_ALLOW_PROTOCOL", if https { "https" } else { "file" })
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "credential.helper=",
            "-c",
            "http.followRedirects=false",
            "-c",
            "submodule.recurse=false",
        ])
        .arg("-c")
        .arg(format!("core.hooksPath={}", home.display()))
        .args([
            "clone",
            "--quiet",
            "--no-local",
            "--no-recurse-submodules",
            "--",
            source,
        ])
        .arg(staged)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(home);
    if let Some(system) = windows_root {
        cmd.env("SystemRoot", &system).env("WINDIR", system);
    }
    if let Some(proxy) = proxy {
        cmd.env("HTTPS_PROXY", proxy).env("HTTP_PROXY", proxy);
    }
    Some(cmd)
}
