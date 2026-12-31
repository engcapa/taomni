//! Only the private Taomni release comparison can run this test host.
use super::ensure;
use std::{env, fs, io, path::Path};
use taomni_plugin_api::services::HOST_PROFILE_ENV;

pub const PROFILE: &str = "/home/qa/data/com.taomni.app.qa";
const RUNTIME: &str = "/opt/input/images";

pub fn desktop() -> io::Result<()> {
    let runtime = Path::new(RUNTIME);
    ensure(
        env::args_os().count() == 1
            && env::current_exe()? == runtime.join("taomni_cef_host_qa")
            && env::current_dir()? == runtime
            && fs::read_link("/proc/1/exe")?.ends_with("bwrap")
            && !Path::new("/workspace").try_exists()?
            && env::var_os("TAOMNI_CEF_QA_CHANNEL").is_none()
            && env::vars_os().all(|(k, _)| !k.as_encoded_bytes().starts_with(b"LD_")),
    )?;
    // SAFETY: read-only queries about this process. The desktop created
    // the session and installed its parent-death signal before exec.
    let parent = unsafe { libc::getppid() };
    let mut signal: libc::c_int = 0;
    ensure(unsafe {
        parent > 1
            && libc::getuid() != 0
            && libc::getgid() != 0
            && libc::getpid() == libc::getsid(0)
            && libc::getpid() == libc::getpgrp()
            && libc::prctl(libc::PR_GET_PDEATHSIG, &mut signal, 0, 0, 0) == 0
            && signal == libc::SIGKILL
    })?;
    ensure(
        fs::read_link(format!("/proc/{parent}/exe"))? == Path::new("/opt/desktop/taomni")
            && unsafe { libc::getppid() } == parent,
    )?;
    let status = fs::read_to_string("/proc/self/status")?;
    for field in ["CapInh", "CapPrm", "CapEff", "CapAmb"] {
        ensure(
            status
                .lines()
                .any(|line| line == format!("{field}:\t0000000000000000")),
        )?;
    }
    ensure(status.lines().any(|line| line == "NoNewPrivs:\t1"))?;
    let network = fs::read_to_string("/proc/net/dev")?;
    let mut devices = network.lines().skip(2);
    ensure(
        devices
            .next()
            .is_some_and(|line| line.trim().starts_with("lo:"))
            && devices.next().is_none(),
    )?;

    // Reject any other location before the SDK opens its profile and
    // data leases. The SDK then independently rechecks the generation.
    let env = env::var(HOST_PROFILE_ENV).map_err(io::Error::other)?;
    ensure(env.len() <= 512)?;
    let data: serde_json::Value = serde_json::from_str(&env)?;
    ensure(
        data["root"] == PROFILE
            && data["context"]["owner"] == "tao-browser"
            && fs::canonicalize(PROFILE)? == Path::new(PROFILE),
    )
}
