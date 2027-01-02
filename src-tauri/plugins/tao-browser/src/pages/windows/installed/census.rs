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
        System::{JobObjects::*, ProcessStatus::*, Threading::*},
        UI::Shell::CommandLineToArgvW,
    },
};

pub(super) struct Census {
    pub(super) job: OwnedHandle,
    pub(super) browser: u32,
    pub(super) network: Option<u32>,
    pub(super) gpu: Option<u32>,
    pub(super) observed: BTreeMap<u32, u8>,
    held: BTreeMap<u32, OwnedHandle>,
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
                if matches!(boundary, Boundary::Diagnostic { .. }) {
                    let role = diagnostic_role(args, &runtime.startup)?;
                    security::diagnostic(&process)?;
                    return Ok((process, role, true));
                }
                let role = role(&args, &runtime.startup)?;
                super::observation::stage(match role {
                    b'n' => "network-token",
                    b'g' => "gpu-token",
                    _ => "child-token",
                });
                match security::child(&process, role, runtime, profile) {
                    Ok(()) => Ok((process, role, true)),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        // A previously admitted process cannot return to startup.
                        if role != b'r' || self.observed.contains_key(&pid) {
                            return Err(failed());
                        }
                        Ok((process, role, false))
                    }
                    Err(e) => Err(e),
                }
            };
            let (process, role) = match identify() {
                Ok((process, _, false)) => {
                    self.lockdown.entry(pid).or_insert(process);
                    continue;
                }
                Ok((process, role, true)) => (process, role),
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
                    if gpu_required {
                        graphics(&process)?;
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
fn diagnostic_role(mut args: Vec<String>, startup: &Path) -> io::Result<u8> {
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
    match role(&args, startup)? {
        verified @ (b'g' | b'n' | b's' | b'r') => Ok(verified),
        _ => Err(failed()),
    }
}

fn role(args: &[String], startup: &Path) -> io::Result<u8> {
    let mut flags = BTreeMap::new();
    for arg in args {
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
            | "disable-gpu"
            | "disable-gpu-compositing"
            | "allow-sandbox-debugging" => return Err(failed()),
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
    match (
        get("type"),
        get("utility-sub-type"),
        get("service-sandbox-type"),
    ) {
        (Some("gpu-process"), None, None)
            if get("use-angle") == Some("d3d11") && get("use-gl") == Some("angle") =>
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

fn graphics(process: &OwnedHandle) -> io::Result<()> {
    super::observation::stage("gpu-modules");
    let mut modules = [null_mut(); 512];
    let mut size = 0;
    // SAFETY: module values are borrowed identifiers within the held GPU
    // process. No module is executed or loaded by this check.
    if unsafe {
        K32EnumProcessModules(
            process.as_raw_handle(),
            modules.as_mut_ptr(),
            size_of_val(&modules) as u32,
            &mut size,
        )
    } == 0
        || size as usize > size_of_val(&modules)
    {
        return Err(failed());
    }
    let mut loaded = BTreeSet::new();
    for module in modules.iter().take(size as usize / size_of::<usize>()) {
        let mut text = [0u16; 260];
        // SAFETY: name length is bounded by the supplied wide buffer.
        let count = unsafe {
            K32GetModuleBaseNameW(process.as_raw_handle(), *module, text.as_mut_ptr(), 260)
        } as usize;
        if count == 0 || count >= 260 {
            return Err(failed());
        }
        loaded.insert(String::from_utf16_lossy(&text[..count]).to_ascii_lowercase());
    }
    if loaded.contains("d3d10warp.dll") || loaded.contains("d3d12warp.dll") {
        super::observation::stage("gpu-warp");
        return Err(failed());
    }
    if loaded.contains("vk_swiftshader.dll") {
        super::observation::stage("gpu-swiftshader");
        return Err(failed());
    }
    if !loaded.contains("d3d11.dll") || !loaded.contains("dxgi.dll") {
        super::observation::stage("gpu-missing-d3d11");
        return Err(failed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_and_diagnostic_role_receipts_are_mutually_exclusive() {
        let root = Path::new("unused");
        let ordinary = vec!["--type=renderer".to_owned()];
        assert_eq!(role(&ordinary, root).unwrap(), b'r');
        assert!(diagnostic_role(ordinary.clone(), root).is_err());
        let mut diagnostic = ordinary;
        diagnostic.push("--no-sandbox".to_owned());
        assert!(role(&diagnostic, root).is_err());
        assert_eq!(diagnostic_role(diagnostic.clone(), root).unwrap(), b'r');
        for invalid in [
            "--no-sandbox",
            "--no-sandbox=false",
            "--disable-web-security",
            "--ignore-certificate-errors",
            "--remote-debugging-pipe",
            "--remote-debugging-port=9222",
            "--use-fake-device-for-media-stream",
            "--disable-gpu-sandbox",
            "--type=utility",
        ] {
            let mut failed = diagnostic.clone();
            failed.push(invalid.to_owned());
            assert!(diagnostic_role(failed, root).is_err(), "{invalid}");
        }
        for (service, sandbox) in [
            ("audio.mojom.AudioService", "audio"),
            ("video_capture.mojom.VideoCaptureService", "video_capture"),
        ] {
            let args = vec![
                "--type=utility".into(),
                format!("--utility-sub-type={service}"),
                format!("--service-sandbox-type={sandbox}"),
                "--no-sandbox".into(),
            ];
            assert!(diagnostic_role(args, root).is_err());
        }
    }

    #[test]
    fn require_unique_hardware_and_network_roles() {
        let startup = Path::new("unused");
        let mut flags = vec![
            "--type=gpu-process".into(),
            "--use-angle=d3d11".into(),
            "--use-gl=angle".into(),
        ];
        assert_eq!(role(&flags, startup).unwrap(), b'g');
        for bad in [
            "--type=renderer",
            "--no-sandbox",
            "--use-angle=warp",
            "--ignore-certificate-errors",
        ] {
            flags.push(bad.to_owned());
            assert!(role(&flags, startup).is_err());
            flags.pop();
        }
        let mut slot = None;
        assert!(singleton(&mut slot, Some(130), 131).is_err());
        assert!(singleton(&mut None, Some(130), 130).is_ok());
    }
}
