//! Containment belongs to this host. Never accept a job name, an inherited
//! job or a process ID from the renderer, a manifest or a page.
use super::failed;
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT, WAIT_TIMEOUT},
    Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject,
        },
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{GetExitCodeProcess, GetProcessId, WaitForSingleObject},
    },
};

mod pipes;
mod spawn;
mod trust;
pub(super) use pipes::duplex;
pub(super) use spawn::local_name;

/// Created by this job, never constructed by a page or the installer.
pub struct Channels {
    pub control: File,
    pub(super) session: File,
    pub pid: u32,
}

pub struct Job {
    job: OwnedHandle,
    browser: Option<OwnedHandle>,
    // A failed handshake drops the observer before the caller drains this
    // job. Keep the verified installation locked until the last child exits.
    runtime: std::sync::Mutex<Option<std::sync::Arc<super::installed::Runtime>>>,
}

fn private(handle: &impl AsRawHandle) -> bool {
    let mut flags = 0;
    // SAFETY: the owner keeps the handle live and flags is writable.
    unsafe {
        GetHandleInformation(handle.as_raw_handle(), &mut flags) != 0
            && flags & HANDLE_FLAG_INHERIT == 0
    }
}

impl Job {
    pub(super) fn hold(
        &mut self,
        runtime: std::sync::Arc<super::installed::Runtime>,
    ) -> io::Result<()> {
        let slot = self.runtime.get_mut().map_err(|_| failed())?;
        if slot.is_some() || self.browser.is_some() {
            return Err(failed());
        }
        *slot = Some(runtime);
        Ok(())
    }
    pub(super) fn observation_handle(&self) -> io::Result<OwnedHandle> {
        self.job.try_clone()
    }
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: unnamed job, default security, no inherited handle.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the successful call transfers a fresh kernel handle.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the buffer type and size match JobObjectExtendedLimitInformation.
        if !private(&job)
            || unsafe {
                SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of_val(&info) as u32,
                )
            } == 0
        {
            return Err(failed());
        }
        Ok(Self {
            job,
            browser: None,
            runtime: Default::default(),
        })
    }

    /// Called exactly once, before the installer-approved process is resumed.
    /// The creator retains the suspended-child guard until this succeeds.
    fn enroll(&mut self, browser: OwnedHandle) -> io::Result<()> {
        // SAFETY: owned process and job handles remain live during enrollment.
        let pid = unsafe { GetProcessId(browser.as_raw_handle()) };
        if self.browser.is_some()
            || !private(&browser)
            || pid == 0
            || pid == std::process::id()
            || unsafe {
                AssignProcessToJobObject(self.job.as_raw_handle(), browser.as_raw_handle())
            } == 0
        {
            return Err(failed());
        }
        self.browser = Some(browser);
        Ok(())
    }

    pub(super) fn pid(&self) -> Option<u32> {
        let process = self.browser.as_ref()?.as_raw_handle();
        let mut member = 0;
        // SAFETY: both handles belong to this live job. No PID-based reopen.
        unsafe {
            let pid = GetProcessId(process);
            (pid != 0
                && WaitForSingleObject(process, 0) == WAIT_TIMEOUT
                && IsProcessInJob(process, self.job.as_raw_handle(), &mut member) != 0
                && member != 0)
                .then_some(pid)
        }
    }

    pub(super) fn verify_pipe(&self, pipe: &File) -> io::Result<u32> {
        let expected = self.pid().ok_or_else(failed)?;
        let handle = pipe.as_raw_handle();
        let (mut client, mut server) = (0, 0);
        // SAFETY: the pipe borrows a live File, both outputs are writable.
        let matched = private(pipe)
            && unsafe {
                GetFileType(handle) == FILE_TYPE_PIPE
                    && GetNamedPipeServerProcessId(handle, &mut server) != 0
                    && server == std::process::id()
                    && GetNamedPipeClientProcessId(handle, &mut client) != 0
                    && client == expected
            };
        if !matched || self.pid() != Some(expected) {
            return Err(failed());
        }
        Ok(expected)
    }

    fn empty(&self) -> io::Result<bool> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the output structure and buffer length match the selected class.
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses == 0)
    }

    pub(super) fn exit_code(&self) -> io::Result<u32> {
        let browser = self.browser.as_ref().ok_or_else(failed)?;
        let mut code = 0;
        // SAFETY: the job is empty and the original handle still pins the PID.
        if !self.empty()?
            || unsafe {
                WaitForSingleObject(browser.as_raw_handle(), 0) != 0
                    || GetExitCodeProcess(browser.as_raw_handle(), &mut code) == 0
            }
        {
            return Err(failed());
        }
        Ok(code)
    }

    pub(super) fn finish(&self) -> io::Result<()> {
        self.drain()?;
        self.runtime.lock().map_err(|_| failed())?.take();
        Ok(())
    }
    fn drain(&self) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !self.empty()? && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if self.empty()? {
            return Ok(());
        }
        // SAFETY: only this host's unnamed, non-inheritable job can reach here.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while !self.empty()? {
            if Instant::now() >= deadline {
                return Err(failed());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
