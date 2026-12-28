//! The provider gets only child stdio, never a discovery or lease handle.
use super::{Result, require, token::Owned};
use std::{
    io::pipe,
    os::windows::io::{AsRawHandle, OwnedHandle},
    process::{ChildStderr, ChildStdin, ChildStdout},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE},
    System::Threading::GetCurrentProcess,
};

pub struct Streams {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: ChildStderr,
}

pub(super) struct ChildEnds([Owned; 3]);

fn inherit(handle: impl AsRawHandle) -> Result<Owned> {
    let current = unsafe { GetCurrentProcess() };
    let mut raw = null_mut();
    require(
        unsafe {
            DuplicateHandle(
                current,
                handle.as_raw_handle(),
                current,
                &mut raw,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            )
        } != 0,
    )?;
    Owned::handle(raw)
}

impl ChildEnds {
    pub(super) fn pair() -> Result<(Self, Streams)> {
        let (input, writer) = pipe().map_err(|_| ())?;
        let (reader, output) = pipe().map_err(|_| ())?;
        let (errors, stderr) = pipe().map_err(|_| ())?;
        let streams = Streams {
            stdin: ChildStdin::from(OwnedHandle::from(writer)),
            stdout: ChildStdout::from(OwnedHandle::from(reader)),
            stderr: ChildStderr::from(OwnedHandle::from(errors)),
        };
        Ok((
            Self([inherit(input)?, inherit(output)?, inherit(stderr)?]),
            streams,
        ))
    }

    pub(super) fn handles(&self) -> [HANDLE; 3] {
        self.0.each_ref().map(|handle| handle.0)
    }
}
