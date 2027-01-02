//! Bind image inspection and renderer departure to the same Windows Job.
use super::super::{observation, renderer_watch};
use super::{Census, Runtime, failed, members::Departure};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::File,
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{JobObjects::IsProcessInJob, Threading::*},
};

impl Census {
    pub(super) fn process(&self, pid: u32, runtime: &Runtime) -> io::Result<OwnedHandle> {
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
        // SAFETY: retain both handles until all OS queries finish.
        if unsafe { IsProcessInJob(raw, self.job.as_raw_handle(), &mut member) } == 0 || member == 0
        {
            observation::stage("child-job");
            return Err(failed());
        }
        // SAFETY: only an actual signal is an exit observation.
        let state = unsafe { WaitForSingleObject(raw, 0) };
        if state == WAIT_OBJECT_0 {
            observation::stage(match self.observed.get(&pid).copied() {
                Some(b'r') => "renderer-exit",
                Some(b'a' | b'v') => "media-exit",
                Some(b's') => "storage-exit",
                Some(b'g' | b'n') => "required-exit",
                _ => "unverified-exit",
            });
            return Err(failed());
        }
        if state != WAIT_TIMEOUT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // SAFETY: count bounds the writable UTF-16 buffer.
        if unsafe {
            QueryFullProcessImageNameW(raw, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut count)
        } == 0
        {
            observation::stage("child-path");
            return Err(failed());
        }
        let image = File::open(OsString::from_wide(&path[..count as usize]))?;
        if !crate::pages::contexts::same(runtime.executable()?, &image)? {
            // An actual file identity mismatch is never a lifecycle race.
            observation::stage("child-file");
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(process)
    }

    pub(super) fn renderer_departed(&self, pid: u32, before: &BTreeSet<u32>) -> io::Result<bool> {
        let Some(handle) = self.held.get(&pid) else {
            return Ok(false);
        };
        let mut removal = Departure::new(self.browser, pid, before);
        renderer_watch::departed(
            self.observed.get(&pid).copied(),
            // SAFETY: the retained original process object prevents PID reuse.
            |limit| unsafe { WaitForSingleObject(handle.as_raw_handle(), limit) == WAIT_OBJECT_0 },
            || {
                observation::stage("renderer-churn");
                let sample = self.member_list()?;
                removal
                    .present(
                        sample,
                        || {
                            let info = self.accounting()?;
                            Ok((info.ActiveProcesses, info.TotalProcesses))
                        },
                        &self.observed,
                        &self.held,
                        &self.lockdown,
                    )
                    .map_err(|_| failed())
            },
            std::time::Instant::now,
            std::thread::sleep,
        )
    }
}
