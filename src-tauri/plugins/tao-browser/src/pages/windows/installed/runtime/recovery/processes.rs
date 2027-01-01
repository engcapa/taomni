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
        ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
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
    confirm_exit(|| scan(expected, &image))
}

// A terminated job can report zero members while ToolHelp still lists an
// exiting process that denies queries. Keep the verified image pinned, drop
// the old snapshot and require a complete new census before any cleanup.
fn confirm_exit(mut census: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for delay in [10, 20, 40, 80, 160, 320] {
        match census() {
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    census()
}

fn scan(expected: &str, image: &File) -> io::Result<()> {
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
            check(entry.th32ProcessID, image)?;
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

#[test]
fn retiring_process_requires_a_complete_census_after_access_denied() {
    let denied = || io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32);
    let mut observations = [Err(denied()), Err(denied()), Ok(())].into_iter();
    confirm_exit(|| observations.next().unwrap()).unwrap();
    assert_eq!(observations.len(), 0);
    let mut blocked = [Err(denied()), Err(failed())].into_iter();
    assert!(confirm_exit(|| blocked.next().unwrap()).is_err());
    assert_eq!(blocked.len(), 0);
    let err = confirm_exit(|| Err(denied())).unwrap_err();
    assert_eq!(err.raw_os_error(), Some(ERROR_ACCESS_DENIED as i32));
}
