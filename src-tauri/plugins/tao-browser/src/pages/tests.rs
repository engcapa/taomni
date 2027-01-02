use super::*;
use crate::Session;
use std::time::Duration;
use tungstenite::{Message, client::IntoClientRequest};

#[test]
fn only_application_identity_uses_core_snapshot() {
    let proxy = Network::Manual {
        kind: taomni_browser_routing::portable::ProxyKind::Http,
        host: "127.0.0.1".into(),
        port: 39181,
    };
    assert_eq!(
        effective_network(&Network::Application, Some(&proxy)),
        &proxy
    );
    assert_eq!(
        effective_network(&Network::Application, Some(&Network::Reconfigure)),
        &Network::Reconfigure
    );
    assert_eq!(
        effective_network(&Network::Application, None),
        &Network::Application
    );
    assert_eq!(
        effective_network(&Network::Direct, Some(&proxy)),
        &Network::Direct
    );
    assert_eq!(effective_network(&proxy, Some(&Network::Direct)), &proxy);
}

#[test]
fn isolates_cache_paths_and_requires_confirmed_release() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    let mut owner = serde_json::from_value::<Request>(request(&session))
        .unwrap()
        .resolve(&session)
        .unwrap()
        .owner;
    let data = session.store.data_path();
    let root = contexts::Root::claim(data, &owner).unwrap();
    assert!(contexts::Root::claim(data, &owner).is_err());
    let first = root.context(&owner, false).unwrap();
    assert!(first.admits(&owner, false));
    assert!(!first.admits(&owner, true));
    let private = root.context(&owner, true).unwrap();
    assert!(private.cache().is_none());
    assert!(private.admits(&owner, true));
    assert!(!private.admits(&owner, false));
    assert_eq!(std::fs::read_dir(private.root()).unwrap().count(), 1);
    owner.identity = Uuid::new_v4();
    let second = root.context(&owner, false).unwrap();
    assert!(!first.admits(&owner, false));
    assert!(!private.admits(&owner, true));
    assert!(second.admits(&owner, false));
    assert_ne!(first.cache(), second.cache());
    assert_eq!(first.root(), second.root());
    let mut stale = owner.clone();
    stale.generation = Uuid::new_v4();
    assert!(root.context(&stale, false).is_err());
    drop((first, private, second, root));
    let reopened = contexts::Root::claim(data, &owner).unwrap();
    let ticket = reopened.ticket();
    assert!(ticket.available());
    let context = reopened.context(&owner, true).unwrap();
    assert!(!ticket.quarantined());
    context.quarantine();
    assert!(ticket.quarantined());
    assert!(!ticket.available());
    assert!(reopened.context(&owner, false).is_err());
    drop((context, reopened));
    assert!(ticket.quarantined());
    assert!(!ticket.available());
    assert!(data.join(".cef-owner").is_file());
    assert!(contexts::Root::claim(data, &owner).is_err());
}

#[test]
fn rejects_substituted_profile_owner_and_preserves_foreign_marker() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    let owner = serde_json::from_value::<Request>(request(&session))
        .unwrap()
        .resolve(&session)
        .unwrap()
        .owner;
    let data = session.store.data_path();
    let root = contexts::Root::claim(data, &owner).unwrap();
    let marker = data.join(".cef-owner");
    let ticket = root.ticket();
    std::fs::rename(&marker, data.join("old")).unwrap();
    std::fs::write(&marker, Uuid::new_v4().to_string()).unwrap();
    assert!(root.context(&owner, false).is_err());
    drop(root);
    assert!(!ticket.available());
    assert!(marker.exists());
}

pub(crate) fn handoff_fixture(session: &mut Session) {
    session.pages.platform = Some(Arc::new(CountStarts(AtomicBool::new(false))));
}

struct CountStarts(AtomicBool);

impl Platform for CountStarts {
    fn current(&self, _: Uuid) -> bool {
        true
    }
    fn route(&self, _: &Network) -> Result<&'static str, RpcError> {
        Ok("direct")
    }
    fn start(
        &self,
        _: &Owner,
        _: &url::Url,
        _: &Network,
        _: &contexts::Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        self.0.store(true, Ordering::Release);
        Err(io::ErrorKind::NotConnected.into())
    }
}

#[test]
fn loopback_requires_both_proofs_and_revokes_pending_streams() {
    for action in ["forged", "revoked", "paired"] {
        let root = tempfile::tempdir().unwrap();
        let mut session = Session::open(&root.path().canonicalize().unwrap()).unwrap();
        let platform = Arc::new(CountStarts(AtomicBool::new(false)));
        session.pages.platform = Some(platform.clone());
        let data = request(&session);
        let ticket = session
            .handle("browser/openPage", data.clone(), || Ok(()))
            .unwrap();
        assert!(session.handle("browser/openPage", data, || Ok(())).is_err());
        let host = format!("127.0.0.1:{}", ticket["port"]);
        let mut upgrade = format!("ws://{host}/page").into_client_request().unwrap();
        upgrade
            .headers_mut()
            .insert("origin", "tauri://localhost".parse().unwrap());
        let stream = std::net::TcpStream::connect(&host).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let (mut client, _) = tungstenite::client(upgrade, stream).unwrap();
        assert_eq!(
            client.read().unwrap().into_text().unwrap().as_str(),
            ticket["serverProof"]
        );
        assert!(!platform.0.load(Ordering::Acquire));
        if action == "revoked" {
            session.pages.revoke();
        } else {
            let token = if action == "forged" {
                Uuid::new_v4().to_string()
            } else {
                ticket["token"].as_str().unwrap().to_string()
            };
            client.send(Message::text(token)).unwrap();
        }
        assert!(client.read().is_err());
        session.pages.revoke();
        assert_eq!(platform.0.load(Ordering::Acquire), action == "paired");
        assert!(std::net::TcpStream::connect(&host).is_err());
    }
}

pub(super) fn request(session: &Session) -> Value {
    json!({
        "owner": {
            "hostInstance":session.host_instance, "routeRevision":session.revision,
            "windowInstance":Uuid::new_v4().to_string(),"surfaceId":Uuid::new_v4().to_string(),
            "identityId":session.settings.profile.default_id,"generation":session.pages.generation.to_string()
        },
        "address":"https://example.org/","ephemeral":false,"tabId":"work/1"
    })
}

#[test]
fn rejects_stale_admission_and_keeps_qualified_engine_mandatory() {
    let root = tempfile::tempdir().unwrap();
    let mut s = Session::open(&root.path().canonicalize().unwrap()).unwrap();
    let valid = request(&s);
    let err = s
        .handle("browser/openPage", valid.clone(), || Ok(()))
        .unwrap_err();
    assert_eq!(err.message, "G-CEF-01");
    for field in [
        "generation",
        "hostInstance",
        "identityId",
        "windowInstance",
        "surfaceId",
        "routeRevision",
    ] {
        let mut invalid = valid.clone();
        invalid["owner"][field] = match field {
            "windowInstance" | "surfaceId" => json!(Uuid::nil().to_string()),
            "routeRevision" => json!(1),
            _ => json!(Uuid::new_v4().to_string()),
        };
        assert!(
            serde_json::from_value::<Request>(invalid)
                .unwrap()
                .resolve(&s)
                .is_err()
        );
    }
    for (field, value) in [
        ("address", json!("file:///secret")),
        ("address", json!("example.org")),
        ("ephemeral", json!(true)),
        ("tabId", json!("")),
        ("policy", json!("direct")),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert!(s.handle("browser/openPage", invalid, || Ok(())).is_err());
    }
    assert!(s.pages.workers.is_empty());
}

#[test]
fn private_context_is_unique_and_never_inherits_persistent_identity() {
    let root = tempfile::tempdir().unwrap();
    let s = Session::open(&root.path().canonicalize().unwrap()).unwrap();
    let mut valid = request(&s);
    valid["ephemeral"] = json!(true);
    valid["owner"]["identityId"] = json!("private");
    let input = serde_json::from_value::<Request>(valid).unwrap();
    let first = input.resolve(&s).unwrap();
    let second = input.resolve(&s).unwrap();
    assert_ne!(first.owner.identity, second.owner.identity);
    assert!(first.ephemeral && matches!(first.network, Network::Direct));
    assert_eq!(first.owner.generation, s.pages.generation);
}

#[test]
fn retiring_on_vault_lock_invalidates_the_original_owner_without_writing_preferences() {
    let root = tempfile::tempdir().unwrap();
    let mut session = Session::open(&root.path().canonicalize().unwrap()).unwrap();
    let owner = session.host_instance.clone();
    let profile = session.state()["settings"].clone();
    for invalid in [
        json!({"intent":"retireVault","identityId":"other"}),
        json!({"intent":"retireVault","noSandbox":true}),
    ] {
        assert!(
            session
                .handle("browser/openPage", invalid, || Ok(()))
                .is_err()
        );
        assert_eq!(owner, session.host_instance);
    }
    let request = json!({"intent":"retireVault"});
    assert!(
        session
            .handle("browser/openPage", request.clone(), || Err(
                RpcError::from_code(ErrorCode::InvalidState)
            ))
            .is_err()
    );
    assert_eq!(owner, session.host_instance);
    assert_eq!(
        session
            .handle("browser/openPage", request, || Ok(()))
            .unwrap(),
        json!({"retired":true})
    );
    assert!(session.current(&owner, session.revision).is_err());
    assert_eq!(profile, session.state()["settings"]);
}
