//! Use the unit-test binary as the only child. No CEF, certificate store
//! changes, user profile or external connection.
use super::*;
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    os::windows::io::AsHandle,
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, TRUST_E_NOSIGNATURE},
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS},
};

#[test]
fn pipe_client() {
    let Ok(id) = std::env::var("TAOMNI_TEST_BROWSER_PIPE") else {
        return;
    };
    let nonce = uuid::Uuid::parse_str(&id).unwrap();
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\TaomniBrowserTest-{nonce}"))
        .unwrap();
    let mut input = [0u8; 1];
    file.read_exact(&mut input).unwrap();
    assert_eq!(&input, b"G");
}

#[test]
fn reject_unsigned_image_before_preparing_or_starting_a_process() {
    let root = tempfile::tempdir().unwrap();
    let work = root.path().canonicalize().unwrap();
    let unsigned = File::open(std::env::current_exe().unwrap()).unwrap();
    let mut job = Job::new().unwrap();
    let Err(error) = job.launch(&unsigned, &work) else {
        panic!("unsigned test peer admitted as a browser");
    };
    assert_eq!(error.raw_os_error(), Some(TRUST_E_NOSIGNATURE));
    assert!(job.browser.is_none());
    assert!(job.empty().unwrap());
    assert_eq!(std::fs::read_dir(work).unwrap().count(), 0);
}

#[test]
fn cef_paths_round_trip_without_loss_or_device_names() {
    use std::path::{Component, Path, Prefix};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CEF 目录");
    std::fs::create_dir(&path).unwrap();
    let canonical = path.canonicalize().unwrap();
    let local = local_name(&canonical).unwrap();
    assert_eq!(local.canonicalize().unwrap(), canonical);
    assert!(
        matches!(local.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_)))
    );
    assert!(local_name(&local).is_err());
    // PathBuf::join normalizes .. on a verbatim Windows base. Preserve
    // the raw component so this actually exercises a noncanonical name.
    let mut parent = canonical.as_os_str().to_owned();
    parent.push(r"\..");
    assert!(local_name(Path::new(&parent)).is_err());
    assert!(local_name(&canonical.join("a".repeat(260))).is_err());
    for path in [
        r"relative.exe",
        r"\\.\pipe\ignored",
        r"\\?\GLOBALROOT\ignored",
    ] {
        assert!(local_name(Path::new(path)).is_err());
    }
}

#[test]
fn only_the_enrolled_live_child_can_receive_an_approval() {
    let nonce = uuid::Uuid::new_v4();
    let path = format!(r"\\.\pipe\TaomniBrowserTest-{nonce}");
    let name: Vec<_> = path.encode_utf16().chain([0]).collect();
    // SAFETY: the pipe has a terminated name and no inheritable handles.
    let raw = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            null(),
        )
    };
    assert_ne!(raw, INVALID_HANDLE_VALUE);
    // SAFETY: CreateNamedPipeW returned a unique handle.
    let mut pipe = unsafe { File::from_raw_handle(raw) };
    let mut job = Job::new().unwrap();
    assert!(job.verify_pipe(&pipe).is_err());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pages::windows::job::tests::pipe_client"])
        .env("TAOMNI_TEST_BROWSER_PIPE", nonce.to_string())
        .stdout(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let handle = child.as_handle().try_clone_to_owned().unwrap();
    if let Err(e) = job.enroll(handle) {
        let _ = child.kill();
        let _ = child.wait();
        panic!("test job unavailable {e}");
    }
    assert!(
        job.enroll(child.as_handle().try_clone_to_owned().unwrap())
            .is_err()
    );
    assert!(job.verify_pipe(&tempfile::tempfile().unwrap()).is_err());
    let deadline = Instant::now() + Duration::from_secs(4);
    while job.verify_pipe(&pipe).is_err() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(job.verify_pipe(&pipe).unwrap(), child.id());
    assert!(Job::new().unwrap().verify_pipe(&pipe).is_err());
    pipe.write_all(b"G").unwrap();
    job.finish().unwrap();
    assert!(child.wait().unwrap().success());
    assert!(job.verify_pipe(&pipe).is_err());
    assert!(job.empty().unwrap());
}
