//! The kernel applies the job and capability list at process creation.
//! Never run an ordinary process and attempt to restrict it afterwards.
use super::{
    Result, require,
    token::{Owned, Profile, restricted},
    wide,
};
use std::{
    ffi::c_void,
    mem::size_of,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    Security::SECURITY_CAPABILITIES,
    System::{
        JobObjects::{
            CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject,
        },
        SystemInformation::GetSystemWindowsDirectoryW,
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
            InitializeProcThreadAttributeList,
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
            UpdateProcThreadAttribute, WaitForSingleObject,
        },
        WindowsProgramming::{
            PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
            PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
        },
    },
};

struct Attributes(Vec<usize>);
impl Attributes {
    fn new(count: u32) -> Result<Self> {
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
        }
        require(bytes > 0 && bytes <= 65536)?;
        let mut words = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        require(
            unsafe {
                InitializeProcThreadAttributeList(words.as_mut_ptr().cast(), count, 0, &mut bytes)
            } != 0,
        )?;
        Ok(Self(words))
    }

    // Values are borrowed by the kernel until CreateProcessW. All callers
    // keep the referenced locals live until the list is destroyed.
    unsafe fn put<T>(&mut self, key: u32, value: &T) -> Result<()> {
        require(
            unsafe {
                UpdateProcThreadAttribute(
                    self.0.as_mut_ptr().cast(),
                    0,
                    key as usize,
                    (value as *const T).cast(),
                    size_of::<T>(),
                    null_mut(),
                    null_mut(),
                )
            } != 0,
        )
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

fn environment() -> Result<Vec<u16>> {
    let mut system = vec![0u16; 32768];
    let size =
        unsafe { GetSystemWindowsDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    require(size > 0 && size < system.len())?;
    let path = String::from_utf16(&system[..size]).map_err(|_| ())?;
    let mut env = wide(&format!("SystemRoot={path}"))?;
    env.push(0);
    Ok(env)
}

struct Job(Owned);
impl Job {
    fn new() -> Result<Self> {
        let guard = Owned::handle(unsafe { CreateJobObjectW(null(), null()) })?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        require(
            unsafe {
                SetInformationJobObject(
                    guard.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            } != 0,
        )?;
        Ok(Self(guard))
    }
    fn handle(&self) -> HANDLE {
        self.0.0
    }
    fn verify(&self, process: HANDLE) -> Result<()> {
        let mut belongs = 0;
        require(
            unsafe { IsProcessInJob(process, self.handle(), &mut belongs) } != 0 && belongs != 0,
        )
    }
    fn empty(&self) -> Result<()> {
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        require(
            unsafe {
                QueryInformationJobObject(
                    self.handle(),
                    JobObjectBasicAccountingInformation,
                    (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                )
            } != 0,
        )?;
        require(accounting.ActiveProcesses == 0 && accounting.TotalProcesses == 1)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            TerminateJobObject(self.handle(), 254);
        }
    }
}

// Only a fixed paired check or a verified text-only ACP process can be
// started. Neither accepts a command line from a task or renderer.
enum Mode<'a> {
    Check { port: u16, version: &'a str },
    Text(&'a super::pipes::ChildEnds),
}

impl Mode<'_> {
    fn command(&self) -> Result<Vec<u16>> {
        match self {
            Self::Check { port, version } => {
                require(
                    version.len() <= 64
                        && !version.is_empty()
                        && version
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')),
                )?;
                wide(&format!("taomni-cli.exe {} {port} {version}", crate::CHILD))
            }
            Self::Text(_) => wide("taomni-acp.exe --acp"),
        }
    }
}

// Own every kernel object from creation, even if admission is revoked
// while the initial thread is suspended. An ordinary process is never used.
pub(super) struct Process {
    pub pid: u32,
    job: Job,
    process: Owned,
    thread: Option<Owned>,
    exit: Option<u32>,
}

impl Process {
    pub(super) fn text(
        profile: &Profile,
        root: &Path,
        program: &Path,
        pipes: &super::pipes::ChildEnds,
    ) -> Result<Self> {
        Self::new(profile, root, program, Mode::Text(pipes))
    }

    fn new(profile: &Profile, root: &Path, program: &Path, mode: Mode<'_>) -> Result<Self> {
        let application = wide(program.to_str().ok_or(())?)?;
        let cwd = wide(root.to_str().ok_or(())?)?;
        let mut env = environment()?;
        let mut command = mode.command()?;
        let job = Job::new()?;
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: profile.sid(),
            ..Default::default()
        };
        let packages = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
        let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
        let jobs = [job.handle()];
        // The handle list, if present, includes only the three child ends.
        // The owner ends are not inheritable.
        let handles = match mode {
            Mode::Text(pipes) => Some(pipes.handles()),
            Mode::Check { .. } => None,
        };
        let mut attributes = Attributes::new(4 + u32::from(handles.is_some()))?;
        unsafe {
            attributes.put(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
            attributes.put(
                PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                &packages,
            )?;
            attributes.put(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &children)?;
            attributes.put(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        if let Some(stdinout) = &handles {
            unsafe {
                attributes.put(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, stdinout)?;
            }
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = stdinout[0];
            startup.StartupInfo.hStdOutput = stdinout[1];
            startup.StartupInfo.hStdError = stdinout[2];
        }
        startup.lpAttributeList = attributes.0.as_mut_ptr().cast();
        let mut info = PROCESS_INFORMATION::default();
        let ok = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                i32::from(handles.is_some()),
                CREATE_NO_WINDOW
                    | CREATE_SUSPENDED
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                env.as_mut_ptr().cast::<c_void>(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        require(ok != 0)?;
        let instance = Self {
            pid: info.dwProcessId,
            job,
            process: Owned::handle(info.hProcess)?,
            thread: Some(Owned::handle(info.hThread)?),
            exit: None,
        };
        instance.verify(profile)?;
        Ok(instance)
    }

    pub(super) fn verify(&self, profile: &Profile) -> Result<()> {
        self.job.verify(self.process.0)?;
        restricted(self.process.0, Some(profile.sid()))?;
        require(
            unsafe { WaitForSingleObject(self.process.0, 0) }
                == windows_sys::Win32::Foundation::WAIT_TIMEOUT,
        )
    }

    pub(super) fn resume(&mut self) -> Result<()> {
        let thread = self.thread.take().ok_or(())?;
        require(unsafe { ResumeThread(thread.0) } == 1)
    }

    pub(super) fn poll(&mut self, ms: u32) -> Result<Option<u32>> {
        if self.exit.is_some() {
            return Ok(self.exit);
        }
        match unsafe { WaitForSingleObject(self.process.0, ms) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                require(unsafe { GetExitCodeProcess(self.process.0, &mut code) } != 0)?;
                self.job.empty()?;
                self.exit = Some(code);
                Ok(self.exit)
            }
            windows_sys::Win32::Foundation::WAIT_TIMEOUT => Ok(None),
            _ => Err(()),
        }
    }

    // Duplicate only termination authority for this exact process.
    // Never look up a PID, inherit a handle or keep an extra Job handle.
    pub(super) fn termination_handle(&self) -> Result<std::os::windows::io::OwnedHandle> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::DuplicateHandle,
            System::Threading::{GetCurrentProcess, PROCESS_TERMINATE},
        };
        let mut handle = null_mut();
        // SAFETY: the process handle belongs to this live job and cannot be
        // closed during the duplicate operation. Inheritance is disabled.
        require(
            unsafe {
                DuplicateHandle(
                    GetCurrentProcess(),
                    self.process.0,
                    GetCurrentProcess(),
                    &mut handle,
                    PROCESS_TERMINATE,
                    0,
                    0,
                )
            } != 0
                && !handle.is_null(),
        )?;
        // SAFETY: successful DuplicateHandle produced a distinct handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    pub(super) fn terminate(&self) {
        if self.exit.is_none() {
            unsafe {
                if TerminateJobObject(self.job.handle(), 254) == 0 {
                    let _ = windows_sys::Win32::System::Threading::TerminateProcess(
                        self.process.0,
                        254,
                    );
                }
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.exit.is_none() {
            self.terminate();
            let _ = self.poll(1000);
        }
    }
}

pub(super) fn execute(
    profile: &Profile,
    root: &Path,
    program: &Path,
    port: u16,
    version: &str,
    live: &impl Fn() -> bool,
) -> Result<u32> {
    require(live())?;
    let mut process = Process::new(profile, root, program, Mode::Check { port, version })?;
    require(live())?;
    process.resume()?;
    for _ in 0..80 {
        require(live())?;
        if let Some(code) = process.poll(50)? {
            return Ok(code);
        }
    }
    Err(())
}
