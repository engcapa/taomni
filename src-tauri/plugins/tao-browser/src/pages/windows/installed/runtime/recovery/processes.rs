//! Read-only liveness check. A matching image or an uninspectable candidate
//! vetoes recovery. Never terminate a process or trust a PID from disk.
use super::*;
use std::{
    ffi::OsString,
    os::windows::{
        ffi::OsStringExt,
        io::{FromRawHandle, OwnedHandle},
    },
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
};

fn check(pid: u32, image: &File) -> io::Result<()> {
    // SAFETY: query rights only. The returned process handle pins the PID.
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(());
        }
        return Err(error);
    }
    // SAFETY: owned, non-null handle from OpenProcess.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut path = [0u16; 512];
    let mut count = path.len() as u32;
    // SAFETY: the process handle remains live and path has count elements.
    unsafe {
        if WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_OBJECT_0 {
            return Ok(());
        }
        if QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            path.as_mut_ptr(),
            &mut count,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    let running = File::open(OsString::from_wide(&path[..count as usize]))?;
    if same(image, &running)? {
        return Err(failed());
    }
    Ok(())
}

pub(super) fn require_absent(path: &Path) -> io::Result<()> {
    let image = open(path)?;
    let expected = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(failed)?;
    // SAFETY: a system process snapshot. No memory or command lines are read.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful snapshot transfers one owned handle.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: entry is writable and has the size required by ToolHelp.
    if unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } == 0 {
        return Err(io::Error::last_os_error());
    }
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|&x| x == 0)
            .ok_or_else(failed)?;
        if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(expected) {
            check(entry.th32ProcessID, &image)?;
        }
        // SAFETY: snapshot and initialized entry remain live for the iteration.
        if unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok(());
            }
            return Err(error);
        }
    }
}
