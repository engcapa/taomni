//! Terminate only a child started by this test, after a real loopback page
//! has painted. The next invocation must establish fresh ownership.
use super::*;
use std::{fs, process::Command};

const PROBE: &str = "TAOMNI_TEST_BROWSER_INTERRUPTION";
const CHILD: &str = "pages::windows::installed::qualification::interruption::isolated_host";

fn install() -> (PathBuf, Inventory) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../qa-ui-auto-report/_local/bv2-workbench")
        .canonicalize()
        .unwrap();
    let index = Inventory::load(&path, option_env!("TAOMNI_CEF_RUNTIME_SHA256").unwrap()).unwrap();
    (path, index)
}

fn profile(id: Uuid) -> PathBuf {
    std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("TaoRecovery-{id}"))
}

fn copy_for(root: &Path) -> PathBuf {
    let owner = fs::read_to_string(root.join("plugins/tao-browser/data/.cef-owner")).unwrap();
    let owner = Uuid::parse_str(&owner).unwrap();
    std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("TaomniCefQA-{}", owner.simple()))
}

#[test]
#[ignore = "a subordinate local CEF probe created only by interrupted_host_reopens"]
fn isolated_host() {
    let Ok(raw) = std::env::var(PROBE) else {
        return;
    };
    let id = Uuid::parse_str(&raw).unwrap();
    let root = profile(id);
    assert_eq!(root.canonicalize().unwrap(), root);
    let (install, index) = install();
    let site = index.site;
    let listener = TcpListener::bind(("127.0.0.1", site)).unwrap();
    let tls = index.tls;
    TLS_PORTS.set([tls, index.reject]).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let client = stream.unwrap();
            thread::spawn(move || respond(client, false, site, tls));
        }
    });
    let mut session = crate::Session::leased(&root, id).unwrap();
    runtime::recover(session.store.data_path(), id, &index).unwrap();
    session
        .pages
        .bind(Arc::new(Windows(Arc::new(Installed {
            fixtures: true,
            _orphaned: Vec::new(),
            quarantined: false,
            peers: None,
            generation: id,
            install,
            index,
        }))))
        .unwrap();
    let mut page = Page::open(&mut session, site, 1);
    page.wait(Some([0x56, 0x34, 0x12, 255]));
    let popped = root.join("ready");
    if !popped.exists() {
        File::create_new(popped).unwrap();
        thread::sleep(Duration::from_secs(60));
        panic!("controller did not terminate the first host");
    }
    page.close();
    session
        .pages
        .workers
        .pop()
        .unwrap()
        .handle
        .join()
        .unwrap()
        .unwrap();
}

#[test]
#[ignore = "requires the verified CEF 158 inventory and temporary installation approval"]
fn interrupted_host_reopens() {
    let id = Uuid::new_v4();
    let root = profile(id);
    fs::create_dir(&root).unwrap();
    let data = root.join("plugins/tao-browser/data");
    fs::create_dir_all(&data).unwrap();
    let user_file = data.join("preserve");
    fs::write(&user_file, id.as_bytes()).unwrap();
    let (_, index) = install();
    let spawn = || {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                CHILD,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROBE, id.to_string())
            .spawn()
            .unwrap()
    };
    let mut child = spawn();
    let until = Instant::now() + Duration::from_secs(45);
    while !root.join("ready").exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "first host failed before paint"
        );
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(50));
    }
    eprintln!("First page painted. QA profile {id}");
    assert!(runtime::recover(&data, id, &index).is_err());
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let copy = copy_for(&root);
    eprintln!("Interrupted runtime {}", copy.display());
    let marker = data.join(".cef-owner");
    assert!(marker.exists() && copy.is_dir());
    assert!(runtime::recover(&data, Uuid::new_v4(), &index).is_err());
    let sentinel = copy.join("launch/unexpected");
    fs::write(&sentinel, b"preserve").unwrap();
    assert!(runtime::recover(&data, id, &index).is_err());
    assert_eq!(fs::read(&sentinel).unwrap(), b"preserve");
    fs::remove_file(&sentinel).unwrap();
    assert!(marker.exists() && copy.is_dir());
    let mut second = spawn();
    assert!(second.wait().unwrap().success());
    assert!(!marker.try_exists().unwrap() && !copy.try_exists().unwrap());
    assert_eq!(fs::read(&user_file).unwrap(), id.as_bytes());
    eprintln!("Fresh document verified, prior runtime retired and profile retained");
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires the verified CEF 158 inventory and temporary installation approval"]
fn failed_exit_preserves_the_verified_runtime_until_cold_recovery() {
    let (install, index) = install();
    let generation = Uuid::new_v4();
    let owner = Uuid::new_v4();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().canonicalize().unwrap();
    let marker = data.join(".cef-owner");
    let preserved = data.join("user-data");
    fs::write(&preserved, b"keep").unwrap();
    fs::write(&marker, owner.to_string()).unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&marker)
        .unwrap();
    lock.try_lock().unwrap();
    let runtime = Arc::new(Runtime::create(&index, &install, &data, generation, owner).unwrap());
    let base = runtime.directory.parent().unwrap().to_path_buf();
    let mut job = Job::new().unwrap();
    job.hold(runtime.clone()).unwrap();
    let watch = Watch {
        census: Census::new(job.observation_handle().unwrap(), std::process::id()),
        runtime: Some(runtime),
        profile: data.join("cef"),
        devices: false,
        pipe: lock.try_clone().unwrap(),
        reports: [0; 6],
        last: Instant::now(),
        closed: 0,
        failed: true,
    };
    job.finish().unwrap();
    drop(watch);
    assert!(base.join(".taomni-runtime-owner").is_file());
    assert!(runtime::recover_or_pin(&data, generation, &index).is_err());
    drop(lock);
    assert!(runtime::recover_or_pin(&data, Uuid::new_v4(), &index).is_err());
    assert!(marker.is_file() && base.is_dir());
    assert!(
        runtime::recover_or_pin(&data, generation, &index)
            .unwrap()
            .is_none()
    );
    assert!(!marker.exists() && !base.exists());
    assert_eq!(fs::read(preserved).unwrap(), b"keep");
}
