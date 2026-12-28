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
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
            STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
        },
        WindowsProgramming::PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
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

// The suspended process owns a mapped image even if token validation or
// admission fails. Wait for its exit before removing the staging directory.
struct Lifetime<'a> {
    job: &'a Job,
    process: &'a Owned,
    exited: bool,
}
impl Drop for Lifetime<'_> {
    fn drop(&mut self) {
        if self.exited {
            return;
        }
        unsafe {
            let _ = TerminateJobObject(self.job.handle(), 254);
            let _ = windows_sys::Win32::System::Threading::TerminateProcess(self.process.0, 254);
            WaitForSingleObject(self.process.0, 1000);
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
    let application = wide(program.to_str().ok_or(())?)?;
    let cwd = wide(root.to_str().ok_or(())?)?;
    let mut env = environment()?;
    require(
        version.len() <= 64
            && !version.is_empty()
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')),
    )?;
    let mut command = wide(&format!("taomni-cli.exe {} {port} {version}", crate::CHILD))?;
    let job = Job::new()?;
    let caps = SECURITY_CAPABILITIES {
        AppContainerSid: profile.sid(),
        ..Default::default()
    };
    let packages = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let jobs = [job.handle()];
    let mut attributes = Attributes::new(3)?;
    unsafe {
        attributes.put(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attributes.put(
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            &packages,
        )?;
        attributes.put(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.0.as_mut_ptr().cast();
    let mut info = PROCESS_INFORMATION::default();
    require(live())?;
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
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
    let process = Owned::handle(info.hProcess)?;
    let mut lifetime = Lifetime {
        job: &job,
        process: &process,
        exited: false,
    };
    let thread = Owned::handle(info.hThread)?;
    job.verify(process.0)?;
    restricted(process.0, Some(profile.sid()))?;
    require(live() && unsafe { ResumeThread(thread.0) } == 1)?;
    for _ in 0..80 {
        if !live() {
            break;
        }
        match unsafe { WaitForSingleObject(process.0, 50) } {
            WAIT_OBJECT_0 => {
                lifetime.exited = true;
                let mut code = 0;
                require(unsafe { GetExitCodeProcess(process.0, &mut code) } != 0)?;
                job.empty()?;
                return Ok(code);
            }
            windows_sys::Win32::Foundation::WAIT_TIMEOUT => {}
            _ => break,
        }
    }
    Err(())
}
