//! An enabled WebKitGTK context can still abort its process while starting
//! the sandbox's D-Bus proxy. Isolate the first fixed, offline renderer load
//! from the desktop. This does not disable or configure a host protection.
mod diagnostic;
mod qualification;
use diagnostic::OfflineStderr;
use qualification::Assessment;
pub(crate) use qualification::Qualification;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const HELPER_ARG: &str = "--probe-browser-sandbox-launch";
const DEADLINE: Duration = Duration::from_secs(7);
static ONCE: OnceLock<Assessment> = OnceLock::new();

pub(crate) fn qualification() -> Qualification {
    assessment().qualification
}

fn assessment() -> Assessment {
    *ONCE.get_or_init(|| run_probe().unwrap_or(Assessment::UNKNOWN))
}

pub(crate) fn launch_refusal() -> Option<&'static str> {
    assessment().refusal()
}

fn nonblocking(fd: &impl std::os::fd::AsRawFd) -> bool {
    let fd = fd.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    flags >= 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } >= 0
}

fn stop_probe(child: &mut std::process::Child) {
    // Do not signal a group unless this unreaped child is still live.
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    if let Ok(group) = i32::try_from(child.id()) {
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_probe() -> std::io::Result<Assessment> {
    use std::os::unix::process::CommandExt;
    // Fixed executable and argument; never forward a URL, profile, command
    // or user-supplied parameter. Leave inherited sandbox settings intact.
    let mut child = Command::new(std::env::current_exe()?)
        .arg(HELPER_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let Some(mut errors) = child.stderr.take() else {
        stop_probe(&mut child);
        return Ok(Assessment::UNKNOWN);
    };
    if !nonblocking(&errors) {
        stop_probe(&mut child);
        return Ok(Assessment::UNKNOWN);
    }
    let mut observed = OfflineStderr::default();
    let end = Instant::now() + DEADLINE;
    loop {
        observed.drain(&mut errors);
        match child.try_wait() {
            Ok(Some(status)) => {
                use std::io::Read;
                observed.drain(&mut errors);
                let Some(mut pipe) = child.stdout.take() else {
                    return Ok(Assessment::UNKNOWN);
                };
                // Descendant processes may have inherited stdout. Never wait
                // for unrelated writers once the probe itself has exited.
                if !nonblocking(&pipe) {
                    return Ok(Assessment::UNKNOWN);
                }
                let mut bytes = [0_u8; 96];
                let n = match pipe.read(&mut bytes) {
                    Ok(n) => n,
                    // A remaining descendant may still hold an empty pipe.
                    // No positive authority can come from a missing marker.
                    Err(_) => 0,
                };
                return Ok(Assessment::from_receipts(
                    status,
                    &bytes[..n],
                    observed.host_denied,
                ));
            }
            Err(err) => return Err(err),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => break,
        }
    }
    stop_probe(&mut child);
    Ok(Assessment::UNKNOWN)
}

const TITLE: &str = "Taomni isolated renderer check";
const DOCUMENT: &str = "<!doctype html><meta http-equiv='Content-Security-Policy' content=\"default-src 'none'\"><title>Taomni isolated renderer check</title>";

/// Runs only in a separate process before desktop setup. Never parse input or
/// load an address, user data, JavaScript or resources from a website.
pub fn helper() -> i32 {
    use std::io::Write;
    let code = inspect();
    if let Some(bytes) = qualification::marker(code) {
        let mut stdout = std::io::stdout().lock();
        if stdout
            .write_all(bytes)
            .and_then(|_| stdout.flush())
            .is_err()
        {
            return qualification::INVALID;
        }
    }
    code
}

fn inspect() -> i32 {
    use gtk::prelude::{ContainerExt, WidgetExt};
    use std::{cell::Cell, rc::Rc};
    use webkit2gtk::{LoadEvent, SettingsExt, WebContextExt, WebViewExt};
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &no_core);
    }
    if gtk::init().is_err() {
        return qualification::NO_DISPLAY;
    }
    let context = webkit2gtk::WebContext::new_ephemeral();
    context.set_sandbox_enabled(true);
    if !context.is_sandbox_enabled() {
        return qualification::FLAG_UNAVAILABLE;
    }
    context.set_automation_allowed(false);
    let view = webkit2gtk::WebView::with_context(&context);
    let Some(settings) = WebViewExt::settings(&view) else {
        return qualification::INVALID;
    };
    settings.set_enable_javascript(false);
    let host = gtk::OffscreenWindow::new();
    host.add(&view);
    let loop_ = gtk::glib::MainLoop::new(None, false);
    let finished = Rc::new(Cell::new(false));
    let proven = Rc::new(Cell::new(false));
    let verify = {
        let (finished, proven, loop_) = (finished.clone(), proven.clone(), loop_.clone());
        Rc::new(move |v: &webkit2gtk::WebView| {
            if finished.get()
                && v.uri().as_deref() == Some("about:blank")
                && v.title().as_deref() == Some(TITLE)
            {
                proven.set(true);
                loop_.quit();
            }
        })
    };
    let inspect = verify.clone();
    view.connect_load_changed(move |v, event| {
        if event == LoadEvent::Finished {
            finished.set(true);
            inspect(v);
        }
    });
    view.connect_title_notify(move |v| verify(v));
    let failed = loop_.clone();
    view.connect_load_failed(move |_, _, _, _| {
        failed.quit();
        true
    });
    let terminated = loop_.clone();
    view.connect_web_process_terminated(move |_, _| terminated.quit());
    let timeout = loop_.clone();
    gtk::glib::timeout_add_local_once(DEADLINE - Duration::from_secs(1), move || timeout.quit());
    host.show_all();
    view.load_html(DOCUMENT, Some("about:blank"));
    loop_.run();
    if proven.get() {
        0
    } else {
        qualification::INVALID
    }
}
