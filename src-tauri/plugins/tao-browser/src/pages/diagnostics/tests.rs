use super::*;
use crate::{Session, pages::*, session::driver::Driver};
use std::{sync::mpsc, time::Duration};
use taomni_browser_routing::launch::{Exchange, Grant, Mode, Review, VERSION};

struct Inspect(mpsc::Sender<(Uuid, Uuid, std::path::PathBuf)>);
impl Platform for Inspect {
    fn current(&self, _: Uuid) -> bool {
        true
    }
    fn reviewed_launch(&self) -> bool {
        true
    }
    fn route(&self, n: &Network) -> Result<&'static str, RpcError> {
        assert!(matches!(n, Network::Direct));
        Ok("direct")
    }
    fn diagnostic_blocked(&self, _: &Network) -> Option<&'static str> {
        None
    }
    fn start(
        &self,
        _: &Owner,
        _: &url::Url,
        _: &Network,
        _: &Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        panic!("diagnostic cannot open a page")
    }
    fn diagnose(
        &self,
        owner: &Owner,
        _: &Network,
        ctx: &Context,
        stop: &Control,
    ) -> io::Result<()> {
        assert!(ctx.cache().is_none());
        assert!(ctx.relay.is_none());
        assert!(ctx.admits(owner, true));
        stop.verified();
        self.0
            .send((owner.identity, ctx.launch, ctx.root().to_owned()))
            .unwrap();
        while stop.current() {
            thread::park_timeout(Duration::from_millis(1));
        }
        Ok(())
    }
}

#[test]
fn immediate_proposals_cannot_start_processes_and_only_confirmed_blank_windows_own_temporary_roots()
{
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
    let (tx, rx) = mpsc::channel();
    session.pages.bind(Arc::new(Inspect(tx))).unwrap();
    let mut previous = None;
    for _ in 0..2 {
        let mut request = crate::pages::tests::request(&session);
        let review = Review {
            version: VERSION,
            package_digest: "a".repeat(64),
            launch_id: Uuid::new_v4(),
            immediate: true,
        };
        request["launch"] = json!(Exchange::ReviewBrowserLaunch(review.clone()));
        request["appSnapshot"] = json!({"revision":"a","network":{"mode":"direct"}});
        request["settingsRevision"] = 0.into();
        assert!(
            session
                .handle("browser/openPage", request.clone(), || Ok(()))
                .is_err()
        );
        request["address"] = "about:blank".into();
        let proposal = serde_json::from_value(
            session
                .handle("browser/openPage", request.clone(), || Ok(()))
                .unwrap(),
        )
        .unwrap();
        assert!(rx.try_recv().is_err());
        assert!(!session.store.data_path().join("volatile").exists() || previous.is_some());
        request["launch"] = json!(Exchange::StartBrowser(Grant {
            proposal,
            mode: Mode::Diagnostic,
            relay: None
        }));
        assert_eq!(
            session
                .handle("browser/openPage", request.clone(), || Ok(()))
                .unwrap(),
            json!({"status":"diagnostic"})
        );
        assert!(
            session
                .handle("browser/openPage", request, || Ok(()))
                .is_err()
        );
        let (id, launch, path) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_ne!(id.to_string(), session.settings.profile.default_id);
        assert_eq!(launch, review.launch_id);
        assert!(path.exists() && previous.as_ref() != Some(&path));
        let state = session.state();
        let window = &state["networkStatus"]["diagnostics"]["windows"][0];
        assert_eq!(window["status"], "unsandboxed");
        assert!(
            !state
                .to_string()
                .contains(&path.to_string_lossy().to_string())
        );
        let stop = json!({"identityId":session.settings.profile.default_id,
            "hostInstance":session.host_instance,"revision":0,"edit":{"action":"stopDiagnostic","id":window["id"]}});
        session
            .handle("browser/edit", stop.clone(), || Ok(()))
            .unwrap();
        assert!(session.handle("browser/edit", stop, || Ok(())).is_err());
        assert!(!path.exists());
        previous = Some(path);
    }
    assert_eq!(session.local.revision(), 0);
    assert!(!session.store.data_path().join("cef").exists());
}
