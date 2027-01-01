//! One local server per channel. Both threads share the same Windows file
//! object. A blocking read on a cloned handle could prevent the writer from
//! sending the command that would produce the next frame.
use super::{Job, failed};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_DATA, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::Pipes::{CreateNamedPipeW, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PeekNamedPipe},
};

pub(super) struct Server {
    pub nonce: String,
    pipe: File,
}

impl Server {
    pub fn create() -> io::Result<Self> {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let path = format!(r"\\.\pipe\TaomniBrowser-{nonce}");
        let name: Vec<_> = path.encode_utf16().chain([0]).collect();
        // SAFETY: name is terminated and the server has no inheritable handle.
        let raw = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
                1,
                131072,
                262144,
                0,
                null(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: success transfers ownership of a new handle.
        let pipe = unsafe { File::from_raw_handle(raw) };
        Ok(Self { nonce, pipe })
    }

    pub fn bind(self, job: &Job, until: Instant) -> io::Result<File> {
        // The child opens an existing first instance. No re-connect or
        // re-use is permitted, even if an unexpected peer goes away.
        loop {
            if job.verify_pipe(&self.pipe).is_ok() {
                return Ok(self.pipe);
            }
            if job.pid().is_none() || Instant::now() >= until {
                return Err(failed());
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Data(File);

fn empty(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NO_DATA as i32)
}

impl Read for Data {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let deadline = Instant::now() + Duration::from_secs(12);
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            let mut available = 0;
            // A nonblocking Windows byte pipe may report success with zero
            // bytes while its peer is still alive. Only read pending bytes.
            // SAFETY: we own the sole reader and only request the byte count.
            if unsafe {
                PeekNamedPipe(
                    self.0.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            if available > 0 {
                let size = (available as usize).min(output.len());
                return self.0.read(&mut output[..size]);
            }
            wait(deadline)?;
        }
    }
}

fn wait(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    thread::sleep(Duration::from_millis(1));
    Ok(())
}

impl Write for Data {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.0.write(input) {
                Ok(0) if !input.is_empty() => wait(deadline)?,
                Err(e) if empty(&e) => wait(deadline)?,
                result => return result,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        // No userspace buffer. FlushFileBuffers on a synchronous pipe could
        // wait for the client to drain it while the reader needs this handle.
        Ok(())
    }
}

pub(in crate::pages::windows) fn duplex(
    job: &Job,
    session: File,
) -> io::Result<(impl Read + Send + 'static, impl Write + Send + 'static)> {
    let writer = session.try_clone()?;
    if job.verify_pipe(&session)? != job.verify_pipe(&writer)? {
        return Err(failed());
    }
    Ok((Data(session), Data(writer)))
}
