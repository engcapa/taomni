//! A separate, inert Rust process exercises the real Job, named pipes,
//! browser/openPage and both WebSocket endpoints. No CEF or external sites.
use super::*;
use crate::pages::lifecycle::{Socket, attach, command};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::Read,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

mod relay;

fn connect(key: &str) -> File {
    let id = std::env::var(key).unwrap();
    assert_eq!(Uuid::parse_str(&id).unwrap().simple().to_string(), id);
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\TaomniBrowser-{id}"))
        .unwrap()
}

fn emit(data: &mut File, id: u32, message: &[u8]) {
    let length = (4 + message.len() as u32).to_le_bytes();
    data.write_all(&length).unwrap();
    data.write_all(&id.to_le_bytes()).unwrap();
    data.write_all(message).unwrap();
}

#[test]
fn child() {
    if std::env::var_os("TAOMNI_BROWSER_CONTROL").is_none() {
        return;
    }
    let mut control = connect("TAOMNI_BROWSER_CONTROL");
    let mut data = connect("TAOMNI_BROWSER_DATA");
    let mut startup = [0; 1];
    control.read_exact(&mut startup).unwrap();
    if startup == *b"R" {
        relay::exercise(&mut control);
    } else {
        let mut decision = [0; 1];
        control.read_exact(&mut decision).unwrap();
        assert_eq!(&decision, b"G");
    }
    for name in [
        std::env::args_os().next().unwrap(),
        std::env::current_exe().unwrap().into_os_string(),
        std::env::var_os("LOCALAPPDATA").unwrap(),
        std::env::var_os("TEMP").unwrap(),
    ] {
        assert!(matches!(
            Path::new(&name).components().next(),
            Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_))
        ));
    }
    assert!(std::env::var_os("HTTP_PROXY").is_none());
    assert!(std::env::var_os("TAOMNI_PLUGIN_DIR").is_none());
    loop {
        let raw = crate::session::Session::<Vec<u8>>::read(&mut data).unwrap();
        let id = u32::from_le_bytes(raw[..4].try_into().unwrap());
        match (id, &raw[4..]) {
            (0, payload @ [b'H', ..]) => emit(&mut data, 0, payload),
            (0, [b'O', index @ 1..=2, 0, 0, 0]) => emit(&mut data, (*index).into(), b"open"),
            (0, b"P") => emit(&mut data, 0, b"P"),
            (0, b"Q") => {
                if startup[0] != b'S' {
                    emit(&mut data, 0, b"Q");
                }
                return;
            }
            (1 | 2, packet) => {
                let command: serde_json::Value = serde_json::from_slice(packet).unwrap();
                match command["kind"].as_str().unwrap() {
                    "visibility" if startup[0] == b'X' => std::process::exit(73),
                    "visibility" => {
                        let mut frame = [0; 32];
                        frame[..4].copy_from_slice(b"TB\x01\x01");
                        for offset in [4, 8, 12, 16, 20] {
                            frame[offset] = 1;
                        }
                        frame[28..].copy_from_slice(&[id as u8, 37, 55, 255]);
                        emit(&mut data, id, &frame);
                    }
                    "ack" => (),
                    "close" => {
                        let mut closed = [0; 28];
                        closed[..4].copy_from_slice(b"TB\x01\x03");
                        closed[4] = 2;
                        closed[8] = 1;
                        emit(&mut data, id, &closed);
                        emit(&mut data, id, b"end");
                    }
                    _ => panic!("unexpected command"),
                }
            }
            _ => panic!("unexpected control packet"),
        }
    }
}

struct Fixture {
    generation: Uuid,
    launches: AtomicUsize,
    upstream: Option<relay::Upstream>,
    exits: Arc<Mutex<Vec<u32>>>,
}

struct Child {
    pid: u32,
    reject_exit: bool,
    owner: Owner,
    work: tempfile::TempDir,
    exits: Arc<Mutex<Vec<u32>>>,
}

impl Observer for Child {
    fn admitted(&self, pid: u32) -> bool {
        pid == self.pid && self.work.path().is_dir()
    }
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &Url) -> io::Result<()> {
        assert_eq!(id, 2);
        assert_eq!(self.owner.generation, owner.generation);
        assert_eq!(self.owner.identity, owner.identity);
        assert_ne!(self.owner.surface, owner.surface);
        assert_eq!(destination.as_str(), "https://second.example.org/");
        Ok(())
    }
    fn verify_exit(&mut self, exit_code: u32) -> io::Result<()> {
        self.exits.lock().unwrap().push(exit_code);
        if self.reject_exit {
            return Err(failed());
        }
        Ok(())
    }
}

impl Supervisor for Fixture {
    fn current(&self, generation: Uuid) -> bool {
        generation == self.generation
    }
    fn application(&self) -> AppPolicy<'_> {
        self.upstream
            .as_ref()
            .map_or(AppPolicy::Unavailable, |p| p.route())
    }
    fn launch(&self, job: &mut Job, req: Launch<'_>) -> io::Result<Attached> {
        assert_eq!(req.initial.as_str(), "https://example.org/");
        assert_eq!(req.relay_port.is_some(), self.upstream.is_some());
        for path in [req.root_cache, req.identity_cache.unwrap()] {
            assert!(
                matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
            );
        }
        let work = tempfile::tempdir()?;
        let path = work.path().canonicalize()?;
        let mut channels = job
            .launch_test_peer(&path)
            .expect("enroll suspended test process");
        assert!(job.launch_test_peer(&path).is_err());
        assert!(job.exit_code().is_err());
        assert!(Job::new()?.verify_pipe(&channels.control).is_err());
        let attempt = self.launches.fetch_add(1, Ordering::AcqRel);
        if let Some(upstream) = &self.upstream {
            assert_eq!(attempt, 0);
            let port = req.relay_port.unwrap();
            upstream.observe_port(port);
            channels.control.write_all(b"R")?;
            channels.control.write_all(&port.to_le_bytes())?;
        } else {
            channels.control.write_all(match attempt {
                0 => b"X",
                1 | 3 => b"N",
                2 => b"S",
                _ => panic!("unexpected automatic relaunch"),
            })?;
        }
        Ok(Attached {
            observer: Box::new(Child {
                pid: channels.pid,
                reject_exit: attempt == 3,
                work,
                owner: req.owner.clone(),
                exits: self.exits.clone(),
            }),
            channels,
        })
    }
}

fn visible(socket: &mut Socket) {
    command(
        socket,
        json!({"kind":"visibility","sequence":1,"viewport":1,
                            "visible":true,"width":1,"height":1}),
    );
}

fn wait_stopped(session: &mut crate::Session, expect_success: bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while session
        .pages
        .workers
        .iter()
        .any(|worker| !worker.handle.is_finished())
    {
        assert!(Instant::now() < until, "engine retained a page worker");
        thread::sleep(Duration::from_millis(4));
    }
    for worker in session.pages.workers.drain(..) {
        let result = worker.handle.join().unwrap();
        assert_eq!(result.is_ok(), expect_success, "page shutdown {result:?}");
    }
}

#[test]
fn process_loss_disconnects_both_pages_and_only_explicit_reopen_gets_a_fresh_job() {
    let tmp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture {
        generation: session.pages.generation,
        launches: AtomicUsize::new(0),
        upstream: None,
        exits: Arc::default(),
    });
    session
        .pages
        .bind(Arc::new(Windows(fixture.clone())))
        .unwrap();
    let mut first = attach(&mut session, 1);
    let mut second = attach(&mut session, 2);
    let marker = session.store.data_path().join(".cef-owner");
    assert!(marker.is_file());
    visible(&mut second);
    wait_stopped(&mut session, false);
    assert!(first.read().is_err());
    assert!(second.read().is_err());
    assert_eq!(fixture.launches.load(Ordering::Acquire), 1);
    assert_eq!(*fixture.exits.lock().unwrap(), [73]);
    assert!(!marker.exists());
    close_after_paint(&mut session, true);
    assert_eq!(fixture.launches.load(Ordering::Acquire), 2);
    assert_eq!(*fixture.exits.lock().unwrap(), [73, 0]);
    assert!(!marker.exists());
    drop(session);
    assert!(!marker.exists());
}

fn close_after_paint(session: &mut crate::Session, expect_success: bool) {
    let mut reopened = attach(session, 1);
    visible(&mut reopened);
    let frame = reopened.read().unwrap().into_data();
    assert_eq!(&frame[28..], &[1, 37, 55, 255]);
    command(
        &mut reopened,
        json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
    );
    command(
        &mut reopened,
        json!({"kind":"close","sequence":3,"viewport":1,"force":false}),
    );
    assert_eq!(&reopened.read().unwrap().into_data()[..4], b"TB\x01\x03");
    drop(reopened);
    wait_stopped(session, expect_success);
}

#[test]
fn rejected_exit_blocks_later_page_tickets_and_preserves_the_owner_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture {
        generation: session.pages.generation,
        launches: AtomicUsize::new(3),
        upstream: None,
        exits: Arc::default(),
    });
    session
        .pages
        .bind(Arc::new(Windows(fixture.clone())))
        .unwrap();
    assert!(session.pages.ready());
    close_after_paint(&mut session, false);
    assert_eq!(*fixture.exits.lock().unwrap(), [0]);
    assert_eq!(session.state()["engine"], "blocked");
    assert_eq!(session.pages.route(&Network::Direct).unwrap(), "blocked");
    let request = crate::pages::tests::request(&session);
    assert!(
        session
            .handle("browser/openPage", request, || Ok(()))
            .is_err()
    );
    assert!(session.pages.workers.is_empty());
    let marker = session.store.data_path().join(".cef-owner");
    drop(session);
    assert!(marker.is_file());
}

#[test]
fn zero_exit_without_terminal_reply_is_still_a_protocol_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture {
        generation: session.pages.generation,
        launches: AtomicUsize::new(2),
        upstream: None,
        exits: Arc::default(),
    });
    session
        .pages
        .bind(Arc::new(Windows(fixture.clone())))
        .unwrap();
    close_after_paint(&mut session, false);
    assert_eq!(*fixture.exits.lock().unwrap(), [0]);
}
