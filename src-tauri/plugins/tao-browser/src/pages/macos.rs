//! Native Apple Silicon and Intel engine inventory and AppKit ownership.
//! Plain contexts use the signed network helper. Diagnostic and relay-only
//! contexts retain separate, exact loopback bindings.
use super::{bootstrap::Route, posix::inventory::Entry};
use std::{
    collections::BTreeMap,
    io,
    os::unix::{fs::symlink, net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use taomni_browser_routing::windows_release::{
    MAC_DIAGNOSTIC, MAC_FRAMEWORK, executable, mac_inventory,
};
mod census;
mod diagnostic;
pub(super) use census::Guard;
pub(super) use census::verify_retired;
pub(super) use diagnostic::DiagnosticRelay;

#[cfg(target_arch = "aarch64")]
pub(super) const PLATFORM: &str = "darwin-aarch64";
#[cfg(target_arch = "x86_64")]
pub(super) const PLATFORM: &str = "darwin-x86_64";
pub(super) const IMAGE: &str = "taomni_browser.app/Contents/MacOS/taomni_browser";
const FRAMEWORK: &str =
    "taomni_browser.app/Contents/Frameworks/Chromium Embedded Framework.framework";
const APP: &str = "taomni_browser.app";
const HELPERS: [&str; 5] = ["", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)"];

fn denied() -> io::Error {
    io::Error::other("browser-apple-owner")
}

pub(super) fn layout(files: &BTreeMap<String, Entry>) -> bool {
    mac_inventory(files.keys().map(String::as_str))
        && files
            .iter()
            .all(|(name, entry)| entry.executable == executable(name))
}

/// Select one complete signed app. Never extract the other app or any of
/// its helpers beside a live engine. Both signatures cover the same SDK.
pub(super) fn selected(name: &str, diagnostic: bool) -> Option<std::borrow::Cow<'_, str>> {
    if !diagnostic {
        return (!name.starts_with(MAC_DIAGNOSTIC)).then_some(name.into());
    }
    if name.starts_with(MAC_FRAMEWORK) {
        return Some(format!("{MAC_DIAGNOSTIC}{name}").into());
    }
    (name.starts_with(MAC_DIAGNOSTIC) || matches!(name, "LICENSE.txt" | "CREDITS.html"))
        .then_some(name.into())
}

fn tool(absolute: &str, args: &[&str], path: &Path) -> io::Result<()> {
    let mut cmd = Command::new(absolute);
    // The final -verify_arch argument consumes the remainder of lipo's argv.
    if absolute == "/usr/bin/lipo" {
        cmd.arg(path).args(args);
    } else {
        cmd.args(args).arg(path);
    }
    let done = cmd
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if done.success() {
        Ok(())
    } else {
        Err(denied())
    }
}

pub(super) fn seal(base: &Path) -> io::Result<()> {
    // Reconstruct only the four known SDK aliases in a fresh directory.
    // None of the 4 targets is read from a package-provided symlink.
    let framework = base.join(FRAMEWORK);
    for (link, relative) in [
        ("Versions/Current", "A"),
        (
            "Chromium Embedded Framework",
            "Versions/A/Chromium Embedded Framework",
        ),
        ("Resources", "Versions/A/Resources"),
        ("Libraries", "Versions/A/Libraries"),
    ] {
        let dest = framework.join(link);
        let parent = dest.parent().ok_or_else(denied)?;
        let target = parent.join(relative);
        if parent.canonicalize()? != parent
            || target.canonicalize()? != target
            || dest.symlink_metadata().is_ok()
        {
            return Err(denied());
        }
        symlink(relative, &dest)?;
        if dest.canonicalize()? != target {
            return Err(denied());
        }
    }
    let app = base.join(APP);
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    tool("/usr/bin/lipo", &["-verify_arch", cpu], &base.join(IMAGE))?;
    tool(
        "/usr/bin/lipo",
        &["-verify_arch", cpu],
        &framework.join("Versions/A/Chromium Embedded Framework"),
    )?;
    for suffix in HELPERS {
        let name = format!("taomni_browser Helper{suffix}");
        let helper = app.join(format!("Contents/Frameworks/{name}.app"));
        tool(
            "/usr/bin/lipo",
            &["-verify_arch", cpu],
            &helper.join("Contents/MacOS").join(name),
        )?;
        tool(
            "/usr/bin/codesign",
            &["--verify", "--strict", "--all-architectures"],
            &helper,
        )?;
    }
    tool(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict", "--all-architectures"],
        &app,
    )
}

#[derive(Clone)]
pub(super) struct Display;
impl Display {
    pub fn probe() -> Result<Self, &'static str> {
        if unsafe { libc::getuid() } == 0 {
            return Err("non-root-required");
        }
        let domain = format!("gui/{}", unsafe { libc::getuid() });
        if !Command::new("/bin/launchctl")
            .args(["print", &domain])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err("appkit-session-unavailable");
        }
        Ok(Self)
    }
    pub fn configure(&self, _command: &mut Command) -> io::Result<()> {
        Ok(())
    }
    pub fn name(&self) -> &'static str {
        "appkit"
    }
}
pub(super) fn unavailable() -> Option<&'static str> {
    None
}
pub(super) fn diagnostic_blocked() -> Option<&'static str> {
    // The normal bundle and the separate signed diagnostic entry were
    // verified as one immutable inventory. Refuse before presenting a
    // choice when the OS cannot independently report helper sandbox state.
    (!census::supported()).then_some("signed-helper-sandbox-required")
}

pub(super) fn reap(child: &mut Child, orderly: bool, limit: Duration) -> io::Result<Option<i32>> {
    let group = i32::try_from(child.id()).map_err(|_| denied())?;
    if group <= 1 {
        return Err(denied());
    }
    let until = Instant::now() + limit;
    if orderly {
        while Instant::now() < until {
            if let Some(exit) = child.try_wait()? {
                // Explicitly retain Chromium's nonzero codes, including 2.
                return Ok(exit.code());
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    if let Some(exit) = child.try_wait()? {
        return Ok(exit.code());
    }
    if unsafe { libc::getpgid(group) } != group {
        return Err(denied());
    }
    // Block PID reuse by retaining the unreaped group leader until killpg.
    unsafe {
        libc::killpg(group, libc::SIGKILL);
    }
    let _ = child.kill();
    Ok(child.wait()?.code())
}
