//! Opt-in integration probe. No external destination or certificate store.
use super::*;
use serde_json::{Value, json};
use std::{
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};
use tungstenite::{Message, WebSocket, client::IntoClientRequest};

mod interruption;

struct Page {
    socket: WebSocket<TcpStream>,
    sequence: u32,
}
impl Page {
    fn open(session: &mut crate::Session, site: u16, id: u32) -> Self {
        Self::address(
            session,
            format!("http://document.taomni.test:{site}/{id}"),
            id,
        )
    }
    fn address(session: &mut crate::Session, address: String, id: u32) -> Self {
        use taomni_browser_routing::launch::{Exchange, Grant, Mode, Proposal, Review, VERSION};
        let mut request = crate::pages::tests::request(session);
        let snapshot = json!({"revision":"a","network":{"mode":"direct"}});
        let resolved = session
            .handle(
                "browser/resolve",
                json!({
                    "hostInstance": session.host_instance,
                    "revision": session.revision,
                    "windowInstance": request["owner"]["windowInstance"],
                    "identityId": session.settings.profile.default_id,
                    "input": address, "appSnapshot": snapshot,
                }),
                || Ok(()),
            )
            .unwrap();
        assert_eq!(resolved["address"], address);
        assert_ne!(resolved["effective"], "blocked");
        if id == 1
            && !session
                .store
                .data_path()
                .join("local-policy-v1.json")
                .exists()
        {
            assert!(resolved["review"]["id"].is_string());
        }
        request["address"] = address.into();
        request["tabId"] = format!("work/{id}").into();
        request["reviewId"] = resolved["review"]["id"].clone();
        request["owner"]["routeRevision"] = resolved["routeRevision"].clone();
        request["settingsRevision"] = session.revision.into();
        request["appSnapshot"] = snapshot;
        request["launch"] = json!(Exchange::ReviewBrowserLaunch(Review {
            version: VERSION,
            launch_id: Uuid::new_v4(),
            immediate: false,
            package_digest: option_env!("TAOMNI_CEF_RUNTIME_SHA256").unwrap().into(),
        }));
        let proposal: Proposal = serde_json::from_value(
            session
                .handle("browser/openPage", request.clone(), || Ok(()))
                .unwrap(),
        )
        .unwrap();
        assert!(proposal.permits(Mode::Normal));
        assert!(!proposal.ask && !proposal.permits(Mode::Diagnostic));
        request["launch"] = json!(Exchange::StartBrowser(Grant {
            proposal,
            mode: Mode::Normal,
            relay: None,
        }));
        let ticket = session
            .handle("browser/openPage", request.clone(), || Ok(()))
            .unwrap();
        assert!(
            session
                .handle("browser/openPage", request, || Ok(()))
                .is_err()
        );
        let host = format!("127.0.0.1:{}", ticket["port"]);
        let mut request = format!("ws://{host}/page").into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", "http://tauri.localhost".parse().unwrap());
        let stream = TcpStream::connect(host).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        let (mut socket, _) = tungstenite::client(request, stream).unwrap();
        assert_eq!(
            socket.read().unwrap().into_text().unwrap().as_str(),
            ticket["serverProof"]
        );
        socket
            .send(Message::text(ticket["token"].as_str().unwrap()))
            .unwrap();
        if let Err(error) = socket.read().and_then(|response| {
            assert_eq!(response, Message::text("ready"));
            Ok(())
        }) {
            if let Some(worker) = session.pages.workers.pop() {
                eprintln!("engine returned {:?}", worker.handle.join());
            }
            panic!("opening {id} failed {error}");
        }
        let mut page = Self {
            socket,
            sequence: 0,
        };
        page.send(json!({"kind":"visibility","visible":true,"width":640,"height":400}));
        page
    }
    fn send(&mut self, mut payload: Value) {
        self.sequence += 1;
        payload["sequence"] = self.sequence.into();
        payload["viewport"] = 1.into();
        self.socket
            .send(Message::binary(serde_json::to_vec(&payload).unwrap()))
            .unwrap();
    }
    fn wait(&mut self, color: Option<[u8; 4]>) {
        self.wait_result(color, 0)
    }
    fn wait_result(&mut self, color: Option<[u8; 4]>, category: u32) {
        eprintln!("waiting for {color:?}");
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            let data = self.socket.read().unwrap().into_data();
            assert_eq!(&data[..3], b"TB\x01");
            if data[3] == 3 {
                assert!(color.is_none());
                assert_eq!(category, 0);
                return;
            }
            if data[3] == 5 {
                assert_eq!(
                    u32::from_le_bytes(data[12..16].try_into().unwrap()),
                    category,
                    "navigation error"
                );
                if category != 0 {
                    return;
                }
                continue;
            }
            if data[3] == 6 {
                assert_eq!(data.len(), 28);
                assert_eq!(u32::from_le_bytes(data[12..16].try_into().unwrap()), 3);
                assert_eq!(
                    u32::from_le_bytes(data[16..20].try_into().unwrap()),
                    0x10101
                );
                continue;
            }
            if data[3] == 2 {
                continue;
            }
            assert_eq!(data[3], 1);
            let frame = u64::from_le_bytes(data[20..28].try_into().unwrap());
            self.send(json!({"kind":"ack","frame":frame}));
            if let Some(pixel) = color
                && data.len() == 28 + 640 * 400 * 4
                && data[data.len() - 8..data.len() - 4] == pixel
            {
                return;
            }
        }
        panic!("no matching CEF pixels");
    }
    fn close(mut self) {
        self.send(json!({"kind":"close","force":false}));
        self.wait(None);
    }
}

fn respond(mut client: TcpStream, proxy: bool, site: u16, tls: u16) -> Option<u8> {
    // Accepted sockets can inherit the listener's nonblocking mode on Windows.
    // Never reset a speculative connection before Chromium has sent its GET.
    client.set_nonblocking(false).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut bytes = [0; 8192];
    let mut n = 0;
    while !bytes[..n].windows(4).any(|part| part == b"\r\n\r\n") {
        let count = client.read(&mut bytes[n..]).ok()?;
        if count == 0 {
            return None;
        }
        n += count;
    }
    let request = std::str::from_utf8(&bytes[..n]).unwrap();
    if proxy && request.starts_with(&format!("CONNECT 127.0.0.1:{tls} HTTP/1.1\r\n")) {
        assert!(
            !request
                .to_ascii_lowercase()
                .contains("proxy-authorization:")
        );
        // Keep this fixture connection visible to IP Helper, just like a
        // successful GET. The desktop ETW case rejects immediately.
        thread::sleep(Duration::from_millis(260));
        write!(
            client,
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        return Some(6);
    }
    let origin = format!("http://document.taomni.test:{site}");
    let prefix = if proxy { origin.as_str() } else { "" };
    let path = request
        .lines()
        .next()
        .unwrap()
        .strip_prefix("GET ")
        .unwrap()
        .strip_prefix(prefix)
        .unwrap()
        .strip_suffix(" HTTP/1.1")
        .unwrap();
    assert!(
        !request
            .to_ascii_lowercase()
            .contains("proxy-authorization:")
    );
    let (id, color) = match (proxy, path) {
        (false, "/1") => (1, "#123456"),
        (false, "/2") => (2, "#234567"),
        (false, "/3") => (3, "#345678"),
        (true, "/4") => (4, "#345679"),
        (false, "/5") => (5, "#34567a"),
        _ => panic!("unexpected controlled request"),
    };
    let page = format!(
        r##"<!doctype html><meta charset="UTF-8"><style>html{{background:#fff}}input{{width:300px;height:90px}}</style>
    <input><script>for(const api of ["RTCPeerConnection","webkitRTCPeerConnection","RTCIceTransport","WebTransport"])
      if(typeof globalThis[api] !== "undefined")throw new Error("network API exposed");
    document.documentElement.style.background="{color}";
    const i=document.querySelector("input");i.onclick=()=>document.documentElement.style.background="#456789";
    i.oninput=()=>{{if(i.value==="x你好")document.documentElement.style.background="#56789a"}};</script>"##
    );
    eprintln!("validated controlled route {id} proxy={proxy}");
    // Hold the connection across the supervisor's endpoint sampling window.
    thread::sleep(Duration::from_millis(260));
    write!(
        client,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{page}",
        page.len()
    ).unwrap();
    Some(id)
}

#[test]
#[ignore = "requires the separately verified x64 158 inventory and temporary installation approval"]
fn installed_engine_navigates_two_pages_and_closes() {
    let install = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../qa-ui-auto-report/_local/bv2-workbench")
        .canonicalize()
        .unwrap();
    let pin = option_env!("TAOMNI_CEF_RUNTIME_SHA256").expect("missing compiled inventory digest");
    let index = Inventory::load(&install, pin).unwrap();
    let site = index.site;
    let proxy = index.proxy;
    let tls = index.tls;
    TLS_PORTS.set([tls, index.reject]).unwrap();
    let listeners = [site, proxy].map(|port| {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    });
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let server = thread::spawn(move || {
        let mut workers = Vec::new();
        while !done.load(Ordering::Acquire) {
            for (i, listener) in listeners.iter().enumerate() {
                if let Ok((client, _)) = listener.accept() {
                    assert!(workers.len() < 32);
                    workers.push(thread::spawn(move || respond(client, i == 1, site, tls)));
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        workers
            .into_iter()
            .filter_map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let tmp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
    let generation = session.pages.generation;
    session
        .pages
        .bind(Arc::new(Windows(Arc::new(Installed {
            fixtures: true,
            _orphaned: Vec::new(),
            quarantined: false,
            peers: None,
            generation,
            install,
            index,
        }))))
        .unwrap();
    let mut first = Page::open(&mut session, site, 1);
    first.wait(Some([0x56, 0x34, 0x12, 255]));
    eprintln!("first document");
    let mut second = Page::open(&mut session, site, 2);
    second.wait(Some([0x67, 0x45, 0x23, 255]));
    second.close();
    first.send(json!({"kind":"navigate","revision":session.routes.revision(&session.settings.profile.default_id),"address":format!("http://document.taomni.test:{site}/3")}));
    first.wait(Some([0x78, 0x56, 0x34, 255]));
    first.send(json!({"kind":"focus","focused":true}));
    for action in ["down", "up"] {
        first.send(json!({"kind":"pointer","action":action,"x":40,"y":30,"button":0}));
    }
    first.wait(Some([0x89, 0x67, 0x45, 255]));
    first.send(json!({"kind":"key","code":"KeyX","down":true,"keyCode":88,"modifiers":0}));
    for (text, commit) in [("x", true), ("nihao", false), ("你好", true)] {
        first.send(json!({"kind":"ime","text":text,"commit":commit}));
    }
    first.send(json!({"kind":"key","code":"KeyX","down":false,"keyCode":88,"modifiers":0}));
    first.wait(Some([0x9a, 0x78, 0x56, 255]));
    eprintln!("navigation, click and exact x你好 matched");
    first.close();
    for worker in session.pages.workers.drain(..) {
        worker.handle.join().unwrap().unwrap();
    }
    let edit = |s: &mut crate::Session, edit: Value| {
        let identity = s.settings.profile.default_id.clone();
        let status = s.network_status();
        let mut params = json!({"identityId":identity,
            "hostInstance":s.host_instance,"revision":s.revision,"edit":edit});
        // Selecting custom immediately after saving it is intentionally
        // idempotent. The two effective route changes must require review.
        if edit["mode"] != "custom" {
            assert!(s.handle("browser/edit", params.clone(), || Ok(())).is_err());
            params["review"] = json!({
                "policyRevision":status["policyRevision"],
                "applicationRevision":status["applicationRevision"],
                "routeRevision":status["identities"][&identity]["routeRevision"],
                "tabs":status["identities"][&identity]["tabs"]
            });
        }
        s.handle("browser/edit", params, || Ok(())).unwrap();
    };
    edit(
        &mut session,
        json!({"action":"saveProxy","kind":"http","host":"127.0.0.1","port":proxy}),
    );
    for (mode, id, blue) in [("custom", 4, 0x79), ("none", 5, 0x7a)] {
        edit(&mut session, json!({"action":"network","mode":mode}));
        let mut tab = Page::open(&mut session, site, id);
        tab.wait(Some([blue, 0x56, 0x34, 255]));
        tab.close();
        session
            .pages
            .workers
            .pop()
            .unwrap()
            .handle
            .join()
            .unwrap()
            .unwrap();
        eprintln!("mode {mode} verified");
        if mode == "custom" {
            let mut page =
                Page::address(&mut session, format!("https://127.0.0.1:{tls}/refused"), 6);
            page.wait_result(None, 2);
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
            eprintln!("refused tunnel closed cleanly");
        }
    }
    let marker = session.store.data_path().join(".cef-owner");
    drop(session);
    assert!(!marker.exists());
    stop.store(true, Ordering::Release);
    assert_eq!(server.join().unwrap(), [1, 2, 3, 4, 6, 5]);
}
