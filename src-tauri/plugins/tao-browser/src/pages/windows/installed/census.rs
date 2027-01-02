//! Inspect only the processes in this host's unnamed Windows Job. Keep the
//! process handles live through token and module checks. Never log argv.
use super::{Runtime, failed, filter::Boundary, security, sockets};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::File,
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::{
        Foundation::{LocalFree, UNICODE_STRING, WAIT_TIMEOUT},
        System::{JobObjects::*, Threading::*},
        UI::Shell::CommandLineToArgvW,
    },
};
mod graphics;

pub(super) struct Census {
    pub(super) job: OwnedHandle,
    pub(super) browser: u32,
    pub(super) network: Option<u32>,
    pub(super) gpu: Option<u32>,
    pub(super) observed: BTreeMap<u32, u8>,
    held: BTreeMap<u32, OwnedHandle>,
    graphics: graphics::Images,
    // A renderer still applying its restricted token cannot receive a
    // page. Pin its PID while checking every other member of the Job.
    lockdown: BTreeMap<u32, OwnedHandle>,
    pub(super) connected: bool,
    pub(super) samples: u32,
}
impl Census {
    pub(super) fn new(job: OwnedHandle, browser: u32) -> Self {
        Self {
            job,
            browser,
            network: None,
            gpu: None,
            observed: BTreeMap::new(),
            held: BTreeMap::new(),
            graphics: graphics::Images::default(),
            lockdown: BTreeMap::new(),
            connected: false,
            samples: 0,
        }
    }
    fn members(&self) -> io::Result<BTreeSet<u32>> {
        // x64 layout: two DWORD counts followed by aligned ULONG_PTR PIDs.
        let mut buf = [0usize; 129];
        let mut size = 0;
        // SAFETY: writable aligned storage with capacity for 128 Job members.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf) as u32,
                &mut size,
            )
        } == 0
        {
            return Err(failed());
        }
        let count = buf[0] >> 32;
        if count == 0 || count > 128 || count != buf[0] as u32 as usize {
            return Err(failed());
        }
        let result: BTreeSet<_> = buf[1..=count].iter().map(|id| *id as u32).collect();
        if !result.contains(&self.browser) || result.len() != count {
            return Err(failed());
        }
        Ok(result)
    }
    fn process(&self, pid: u32, runtime: &Runtime) -> io::Result<OwnedHandle> {
        // SAFETY: only a PID returned by our Job can reach here. Pin identity
        // and confirm membership again before observing any image or token.
        let process = unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(raw)
        };
        let raw = process.as_raw_handle();
        let mut member = 0;
        let mut path = [0u16; 512];
        let mut count = path.len() as u32;
        // SAFETY: the handles remain open and both outputs are writable.
        if unsafe {
            IsProcessInJob(raw, self.job.as_raw_handle(), &mut member) == 0
                || member == 0
                || WaitForSingleObject(raw, 0) != WAIT_TIMEOUT
                || QueryFullProcessImageNameW(
                    raw,
                    PROCESS_NAME_WIN32,
                    path.as_mut_ptr(),
                    &mut count,
                ) == 0
        } {
            return Err(failed());
        }
        let image = File::open(OsString::from_wide(&path[..count as usize]))?;
        if !crate::pages::contexts::same(runtime.executable()?, &image)? {
            return Err(failed());
        }
        Ok(process)
    }

    pub(super) fn pending(&self) -> usize {
        self.lockdown.len()
    }

    pub(super) fn check(
        &mut self,
        runtime: &Runtime,
        profile: &Path,
        boundary: &Boundary,
        gpu_required: bool,
    ) -> io::Result<()> {
        if matches!(boundary, Boundary::Diagnostic { .. }) {
            return Err(failed());
        }
        self.inspect(runtime, profile, boundary, gpu_required)
    }

    pub(super) fn diagnostic(
        &mut self,
        runtime: &Runtime,
        profile: &Path,
        boundary: &Boundary,
        gpu_required: bool,
    ) -> io::Result<()> {
        if !matches!(boundary, Boundary::Diagnostic { .. }) {
            return Err(failed());
        }
        let browser = self.process(self.browser, runtime)?;
        if !arguments(&browser)?.is_empty() {
            return Err(failed());
        }
        security::diagnostic(&browser)?;
        self.inspect(runtime, profile, boundary, gpu_required)
    }

    fn inspect(
        &mut self,
        runtime: &Runtime,
        profile: &Path,
        boundary: &Boundary,
        gpu_required: bool,
    ) -> io::Result<()> {
        let pids = self.members()?;
        if self.lockdown.keys().any(|pid| !pids.contains(pid)) {
            return Err(failed());
        }
        // Pin this decision to the prior, complete GPU census, independent
        // of PID ordering. This same audit must verify that PID and all its
        // signed mappings again before it can release a command or a frame.
        let warp_renderer = gpu_required
            && self.gpu.is_some_and(|pid| {
                pids.contains(&pid)
                    && self.held.contains_key(&pid)
                    && self.observed.get(&pid) == Some(&b'g')
                    && self.graphics.renderer_compositor(boundary, pid)
            });
        let (mut network, mut gpu) = (None, None);
        for &pid in &pids {
            if pid == self.browser {
                continue;
            }
            let identify = || {
                super::observation::stage("child-image");
                let process = self.process(pid, runtime)?;
                super::observation::stage("child-command");
                let args = arguments(&process)?;
                let backend = graphics::Backend::intent(&args);
                if matches!(boundary, Boundary::Diagnostic { .. }) {
                    let role = diagnostic_role(args, &runtime.startup, warp_renderer)?;
                    security::diagnostic(&process)?;
                    return Ok((process, role, true, backend));
                }
                let role = role(&args, &runtime.startup, warp_renderer)?;
                boundary.child(role, &args)?;
                super::observation::stage(match role {
                    b'n' => "network-token",
                    b'g' => "gpu-token",
                    _ => "child-token",
                });
                match security::child(&process, role, runtime, profile) {
                    Ok(()) => Ok((process, role, true, backend)),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        // A previously admitted process cannot return to startup.
                        if role != b'r' || self.observed.contains_key(&pid) {
                            return Err(failed());
                        }
                        Ok((process, role, false, backend))
                    }
                    Err(e) => Err(e),
                }
            };
            let (process, role, backend) = match identify() {
                Ok((process, _, false, _)) => {
                    self.lockdown.entry(pid).or_insert(process);
                    continue;
                }
                Ok((process, role, true, backend)) => (process, role, backend),
                Err(error) => {
                    // A tab may close between the Job snapshot and querying
                    // its token. Only tolerate a previously verified renderer
                    // whose original process is signalled and has left the Job.
                    if self.observed.get(&pid) == Some(&b'r')
                        && self.held.get(&pid).is_some_and(|handle| {
                            // SAFETY: retained handle prevents PID reuse.
                            unsafe { WaitForSingleObject(handle.as_raw_handle(), 100) == 0 }
                        })
                        && !self.members()?.contains(&pid)
                    {
                        continue;
                    }
                    return Err(error);
                }
            };
            if self.observed.get(&pid).is_some_and(|r| *r != role)
                || (self.lockdown.remove(&pid).is_some() && role != b'r')
            {
                return Err(failed());
            }
            match role {
                b'n' => singleton(&mut network, self.network, pid)?,
                b'g' => {
                    singleton(&mut gpu, self.gpu, pid)?;
                    self.graphics.select(backend, boundary)?;
                    if gpu_required {
                        self.graphics.check(&process, boundary, pid)?;
                    }
                }
                _ => (),
            }
            self.observed.insert(pid, role);
            self.held.entry(pid).or_insert(process);
        }
        super::observation::stage("required-children");
        let Some(service) = network else {
            return Err(failed());
        };
        if (gpu_required || self.gpu.is_some()) && gpu.is_none() {
            return Err(failed());
        }
        super::observation::stage("sockets");
        self.connected |= sockets::check(&pids, [service, self.browser], boundary)?;
        self.network = network;
        self.gpu = gpu;
        self.samples += 1;
        if !self.lockdown.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    pub(super) fn complete(&self) -> io::Result<()> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: this information class has a fixed size.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        } == 0
            || info.ActiveProcesses != 0
            || !self.lockdown.is_empty()
            || info.TotalProcesses as usize != self.observed.len() + 1
            || self.samples < 2
            || self.gpu.is_none()
            || self.network.is_none()
            || !self.observed.values().any(|role| *role == b'r')
        {
            return Err(failed());
        }
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn trace_exits(&self) {
        for (pid, process) in &self.held {
            let mut code = 0;
            // SAFETY: the handle is owned until after Job shutdown.
            if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } != 0 {
                eprintln!("child exit {} {code:#x}", self.observed[pid] as char);
            }
        }
    }
}

fn singleton(slot: &mut Option<u32>, previous: Option<u32>, pid: u32) -> io::Result<()> {
    if slot.replace(pid).is_some() || previous.is_some_and(|value| value != pid) {
        return Err(failed());
    }
    Ok(())
}

fn arguments(process: &OwnedHandle) -> io::Result<Vec<String>> {
    let mut buffer = vec![0usize; 8192];
    let mut bytes = 0;
    // SAFETY: the OS writes a UNICODE_STRING with inline data into our
    // aligned buffer. Validate its range and make a terminated local copy.
    let line = unsafe {
        if NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            &mut bytes,
        ) != 0
            || (bytes as usize) < size_of::<UNICODE_STRING>()
            || bytes as usize > buffer.len() * 8
        {
            return Err(failed());
        }
        let value = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        let start = buffer.as_ptr() as usize;
        let address = value.Buffer as usize;
        if address < start + size_of::<UNICODE_STRING>()
            || address % 2 != 0
            || value.Length % 2 != 0
            || address
                .checked_add(value.Length as usize)
                .is_none_or(|end| end > start + bytes as usize)
        {
            return Err(failed());
        }
        let mut copy = std::slice::from_raw_parts(value.Buffer, value.Length as usize / 2).to_vec();
        if copy.contains(&0) {
            return Err(failed());
        }
        copy.push(0);
        copy
    };
    let mut n = 0;
    // SAFETY: CommandLineToArgvW returns n terminated strings in one
    // LocalAlloc buffer, released before any arguments leave the function.
    unsafe {
        let argv = CommandLineToArgvW(line.as_ptr(), &mut n);
        if argv.is_null() {
            return Err(failed());
        }
        let args = (1..n)
            .map(|i| {
                let p = *argv.add(i as usize);
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16(std::slice::from_raw_parts(p, len)).map_err(|_| failed())
            })
            .collect();
        LocalFree(argv.cast());
        args
    }
}

// Only an independently authenticated diagnostic can expect this exact
// child command line. A missing, repeated or valued flag is never evidence.
// Reuse the complete ordinary parser for every remaining restriction.
fn diagnostic_role(mut args: Vec<String>, startup: &Path, warp_renderer: bool) -> io::Result<u8> {
    let at = args
        .iter()
        .position(|s| s == "--no-sandbox")
        .ok_or_else(failed)?;
    args.remove(at);
    for arg in &args {
        let key = arg.split('=').next().ok_or_else(failed)?;
        if matches!(
            key,
            "--enable-media-stream"
                | "--use-fake-device-for-media-stream"
                | "--use-fake-ui-for-media-stream"
                | "--no-zygote"
                | "--disable-extensions-except"
                | "--renderer-cmd-prefix"
                | "--utility-cmd-prefix"
                | "--gpu-launcher"
        ) {
            return Err(failed());
        }
    }
    match role(&args, startup, warp_renderer)? {
        verified @ (b'g' | b'n' | b's' | b'r') => Ok(verified),
        _ => Err(failed()),
    }
}

fn role(args: &[String], startup: &Path, warp_renderer: bool) -> io::Result<u8> {
    let mut flags = BTreeMap::new();
    let mut software_disabled = false;
    let mut compositor = false;
    for arg in args {
        // RenderProcessHostImpl passes this hint when 2D compositing is
        // disabled. Reject repeated, valued, non-canonical or aliased forms.
        const HINT: &str = "disable-gpu-compositing";
        if arg
            .trim_start_matches(['-', '/'])
            .get(..HINT.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(HINT))
        {
            if compositor {
                return Err(failed());
            }
            if arg != "--disable-gpu-compositing" {
                return Err(failed());
            }
            if !warp_renderer {
                return Err(failed());
            }
            compositor = true;
            continue;
        }
        let Some(raw) = arg.strip_prefix("--") else {
            continue;
        };
        let (key, value) = raw.split_once('=').unwrap_or((raw, ""));
        match key {
            "no-sandbox"
            | "disable-gpu-sandbox"
            | "in-process-gpu"
            | "single-process"
            | "disable-web-security"
            | "ignore-certificate-errors"
            | "remote-debugging-port"
            | "remote-debugging-pipe"
            | "enable-unsafe-swiftshader"
            | "ignore-gpu-blocklist"
            | "ignore-gpu-blacklist"
            | "use-gpu-in-tests"
            | "disable-gpu"
            | "allow-sandbox-debugging" => return Err(failed()),
            "disable-d3d11-warp" | "disable-software-rasterizer" => software_disabled = true,
            "type"
            | "utility-sub-type"
            | "service-sandbox-type"
            | "use-angle"
            | "use-gl"
            | "user-data-dir" => {
                if let Some(prev) = flags.insert(key, value)
                    && (key != "user-data-dir" || prev != value)
                {
                    return Err(failed());
                }
            }
            _ => (),
        }
    }
    let get = |key| flags.get(key).copied();
    if compositor && get("type") != Some("renderer") {
        return Err(failed());
    }
    // ANGLE is selected and attested on the GPU, never by a renderer.
    if compositor && (software_disabled || get("use-gl").is_some() || get("use-angle").is_some()) {
        return Err(failed());
    }
    match (
        get("type"),
        get("utility-sub-type"),
        get("service-sandbox-type"),
    ) {
        (Some("gpu-process"), None, None)
            if (get("use-angle") == Some("d3d11")
                || get("use-angle") == Some(graphics::WARP_BACKEND) && !software_disabled)
                && get("use-gl") == Some("angle") =>
        {
            Ok(b'g')
        }
        (Some("renderer"), None, None) => Ok(b'r'),
        (Some("utility"), Some("audio.mojom.AudioService"), Some("audio")) => Ok(b'a'),
        (
            Some("utility"),
            Some("video_capture.mojom.VideoCaptureService"),
            Some("video_capture"),
        ) => Ok(b'v'),
        (Some("utility"), Some("storage.mojom.StorageService"), Some("service")) => Ok(b's'),
        (Some("utility"), Some("network.mojom.NetworkService"), Some("network"))
            if get("user-data-dir").is_some_and(|p| {
                super::super::job::local_name(startup).is_ok_and(|dir| dir.as_os_str() == p)
            }) =>
        {
            Ok(b'n')
        }
        _ => Err(failed()),
    }
}

#[cfg(test)]
mod tests;
