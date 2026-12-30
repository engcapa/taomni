//! One SDK business worker owns the entire offline controller lifetime.
use super::isolated::{self, Entry};
use super::monitor::Monitor;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::Operation;

fn failed() -> RpcError {
    RpcError::from_code(ErrorCode::InvalidState)
}

pub struct Engine {
    child: Child,
    monitor: Option<Monitor>,
    reaped: bool,
}

impl Engine {
    pub fn open(operation: &Operation) -> Result<Self, RpcError> {
        let end = Instant::now() + Duration::from_secs(28);
        // Each binary understands only its own blank experiment. The RPC
        // cannot select or switch the display backend.
        #[cfg(qa_windowless)]
        let entry = Entry::Windowless;
        #[cfg(not(qa_windowless))]
        let entry = Entry::Display;
        let mut command = isolated::command(entry, false).map_err(|_| failed())?;
        command.stderr(Stdio::null());
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: only async-signal-safe syscalls in the single post-fork
        // child, no allocation. Retain the exec-error pipe until exec.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
                    || libc::getppid() != parent
                    || libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 1u32 << 2) != 0
                {
                    return Err(std::io::Error::from_raw_os_error(libc::EPERM));
                }
                Ok(())
            });
        }
        operation.check_current()?;
        let mut session = Engine {
            child: command.spawn().map_err(|_| failed())?,
            reaped: false,
            monitor: None,
        };
        session.expect(operation, b"blank\n", end)?;
        session.monitor = Some(Monitor::arm(&session.child).map_err(|_| failed())?);
        if session.child.try_wait().map_err(|_| failed())?.is_some() {
            return Err(failed());
        }
        Ok(session)
    }

    fn expect(
        &mut self,
        operation: &Operation,
        frame: &[u8],
        end: Instant,
    ) -> Result<(), RpcError> {
        let stdout = self.child.stdout.as_mut().ok_or_else(failed)?;
        let mut fd = libc::pollfd {
            fd: stdout.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        for expected in frame {
            loop {
                operation.check_current()?;
                if Instant::now() >= end {
                    return Err(failed());
                }
                // SAFETY: poll borrows this single initialized descriptor.
                match unsafe { libc::poll(&mut fd, 1, 25) } {
                    0 => continue,
                    1 if fd.revents & libc::POLLIN != 0 => break,
                    _ => return Err(failed()),
                }
            }
            let mut byte = [0];
            stdout.read_exact(&mut byte).map_err(|_| failed())?;
            if byte[0] != *expected {
                return Err(failed());
            }
        }
        operation.check_current()
    }

    pub fn close(mut self, operation: &Operation) -> Result<(), RpcError> {
        let end = Instant::now() + Duration::from_secs(12);
        operation.check_current()?;
        // After this point the close transaction itself must prove the
        // terminal frame, EOF and normal exit within the original deadline.
        drop(self.monitor.take().ok_or_else(failed)?);
        self.child
            .stdin
            .take()
            .ok_or_else(failed)?
            .write_all(b"close\n")
            .map_err(|_| failed())?;
        self.expect(operation, b"closed\n", end)?;
        while Instant::now() < end {
            operation.check_current()?;
            if let Some(status) = self.child.try_wait().map_err(|_| failed())? {
                self.reaped = true;
                let output = self.child.stdout.take().ok_or_else(failed)?;
                let mut fd = libc::pollfd {
                    fd: output.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: explicit hangup without buffered data proves EOF.
                // A leaked writer or extra byte must never block this worker.
                if !status.success()
                    || unsafe { libc::poll(&mut fd, 1, 0) } != 1
                    || fd.revents != libc::POLLHUP
                {
                    return Err(failed());
                }
                return operation.check_current();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(failed())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.monitor.take());
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
