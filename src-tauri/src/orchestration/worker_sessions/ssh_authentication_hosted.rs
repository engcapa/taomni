//! Hosted, serial, release-signed MFA module and disposable SSH peer. The
//! loopback peer enforces the answer and accepts only the fixed read. This
//! test does not claim interoperability with a deployed PAM configuration.
use super::*;
use crate::plugin::PluginRegistry;
use russh::{
    Channel, ChannelId, MethodKind, MethodSet,
    keys::{Algorithm, PrivateKey, ssh_key::HashAlg},
    server,
};
use std::{
    borrow::Cow,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
    time::Instant,
};
use taomni_mfa_engine::otp;
use taomni_plugin_services::OperationKind;
use zeroize::Zeroizing;

const SYNTHETIC: &str = "synthetic-db-value";
const MFA_INPUT: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

#[derive(Default)]
struct Counts {
    prompts: AtomicUsize,
    answers: AtomicUsize,
    commands: AtomicUsize,
}

struct Peer {
    counts: Arc<Counts>,
    first: bool,
    prompted: bool,
    accepted: bool,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> std::result::Result<server::Auth, Self::Error> {
        if self.first || user != "release_reader" || password != SYNTHETIC {
            return Ok(server::Auth::reject());
        }
        self.first = true;
        Ok(server::Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
            partial_success: true,
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        submethods: &str,
        response: Option<server::Response<'a>>,
    ) -> std::result::Result<server::Auth, Self::Error> {
        if !self.first || user != "release_reader" || !submethods.is_empty() || self.accepted {
            return Ok(server::Auth::reject());
        }
        let Some(mut responses) = response else {
            if self.prompted {
                return Ok(server::Auth::reject());
            }
            self.prompted = true;
            self.counts.prompts.fetch_add(1, SeqCst);
            return Ok(server::Auth::Partial {
                name: Cow::Borrowed(""),
                instructions: Cow::Borrowed(""),
                prompts: Cow::Owned(vec![(Cow::Borrowed("Verification code: "), false)]),
            });
        };
        let code = Zeroizing::new(otp::hotp(
            b"12345678901234567890",
            otp::totp_step(now_ms(), 30),
            6,
            otp::OtpAlgorithm::Sha1,
        ));
        self.counts.answers.fetch_add(1, SeqCst);
        if !self.prompted
            || responses.next().as_deref() != Some(code.as_bytes())
            || responses.next().is_some()
        {
            return Ok(server::Auth::reject());
        }
        self.accepted = true;
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> std::result::Result<(), Self::Error> {
        assert!(self.accepted);
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> std::result::Result<(), Self::Error> {
        assert!(self.accepted);
        let command = std::str::from_utf8(data).unwrap();
        assert!(command.starts_with("cd '/srv/taomni/example'"));
        assert!(command.ends_with("rev-parse --verify --end-of-options 'HEAD^{commit}'"));
        assert_eq!(self.counts.commands.fetch_add(1, SeqCst), 0);
        session.channel_success(id)?;
        session.data(id, format!("{}\n", "a".repeat(40)).into_bytes())?;
        session.exit_status_request(id, 0)?;
        session.eof(id)?;
        session.close(id)?;
        Ok(())
    }
}

struct Signed(Arc<PluginRegistry>);
impl Drop for Signed {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

fn enroll(registry: &PluginRegistry, issuer: &str, account: &str) -> String {
    let op = |method, kind, body| {
        registry
            .invoke_scoped(
                "mfa",
                method,
                body,
                &Uuid::new_v4().to_string(),
                kind,
                Instant::now() + Duration::from_secs(15),
            )
            .unwrap()
    };
    assert_eq!(
        op(
            "mfa_initialize_empty",
            OperationKind::InitializeEmptyStore,
            json!({})
        ),
        Value::Null
    );
    op(
        "mfa_add",
        OperationKind::WriteData,
        json!({
            "inputs":[{"issuer":issuer,"accountName":account,"kind":"totp","secret":MFA_INPUT}],
            "skipDuplicates":false
        }),
    )["added"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn state(f: &Fixture, id: &str, wanted: &str) {
    tokio::time::timeout(Duration::from_secs(18), async {
        loop {
            let h = execute_remote(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"history"})),
            )
            .await
            .unwrap();
            redacted(&h);
            let latest = &h["items"][0];
            assert_eq!(latest["operationId"], id);
            if latest["state"] == wanted {
                return;
            }
            assert!(matches!(
                latest["state"].as_str(),
                Some("reading" | "authenticating" | "cancelling")
            ));
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
}

async fn exercise(f: &Fixture, registry: &Arc<PluginRegistry>, port: u16, counts: &Counts) {
    let subscription = f.owner.subscribe("main").unwrap().subscription_id;
    for withdraw in [true, false] {
        let call = |command| execute_remote(f.owner.clone(), "main", f.request(command));
        let decide = |command| {
            authentication::execute(f.owner.clone(),"main",registry.clone(),f.temp.path().into(),
            serde_json::from_value(json!({"generation":"g","subscriptionId":subscription,"taskId":f.task,"dispatchId":f.dispatch(),"command":command})).unwrap())
        };
        let catalog = call(json!({"type":"list"})).await.unwrap();
        let target = &catalog["targets"][0];
        assert_eq!(target["port"], port);
        let reviewed = call(
            json!({"type":"review","route":{"mode":"direct"},"targetRef":target["targetRef"]}),
        )
        .await
        .unwrap();
        let started = call(json!({"type":"start","review":reviewed["review"],"confirmed":true}))
            .await
            .unwrap();
        let id = started["operationId"].as_str().unwrap();
        state(f, id, "awaitingAuthentication").await;
        assert_eq!(counts.answers.load(SeqCst), 0);
        let view = decide(json!({"type":"reviewAuthentication","operationId":id}))
            .await
            .unwrap();
        assert_eq!(view["target"], *target);
        redacted(&view);
        let consent = json!({"type":"authorizeAuthentication","operationId":id,"consent":{
            "view":view["view"],"roundId":view["roundId"],"targetRef":target["targetRef"],
            "expiresAtMs":view["expiresAtMs"],"confirmed":true
        }});
        let read = json!({"action":REVISION,"operationId":id});
        assert!(!f.invoke(read.clone()).ok);
        if withdraw {
            println!("SSH-MFA denied-before-approval!");
            call(json!({"type":"cancel","operationId":id}))
                .await
                .unwrap();
            state(f, id, "unconfirmed").await;
            assert!(decide(consent).await.is_err());
            assert_eq!(counts.answers.load(SeqCst), 0);
            println!("SSH-MFA withdrawn!");
            continue;
        }
        // Start within a usable TOTP interval. Never retry an issued answer.
        let remaining = 30_000 - now_ms() % 30_000;
        if remaining < 10_000 {
            tokio::time::sleep(Duration::from_millis(remaining as u64 + 100)).await;
        }
        let sent = decide(consent.clone()).await.unwrap();
        assert_eq!(sent["status"], "authenticating");
        assert!(decide(consent).await.is_err());
        state(f, id, "ready").await;
        assert_eq!(counts.prompts.load(SeqCst), 2);
        assert_eq!(counts.answers.load(SeqCst), 1);
        assert_eq!(counts.commands.load(SeqCst), 1);
        println!("SSH-MFA server-accepted-once!");
        let result = f.invoke(read.clone()).result.unwrap();
        redacted(&result);
        assert_eq!(result["matches"], true);
        assert_eq!(result.as_object().unwrap().len(), 4);
        assert!(!f.invoke(read).ok);
        state(f, id, "consumed").await;
        println!("SSH-MFA read-once!");
    }
}

#[test]
#[ignore = "GitHub only, signed MFA and ephemeral SSH on loopback"]
fn orchestration_native_signed_ssh_mfa() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = crate::orchestration::store::snapshot::temporary(
        &std::env::temp_dir(),
        "agent-signed-totp-",
    )
    .unwrap();
    let profile = crate::plugin::signed_authentication_profile(temp);
    let registry = Signed(Arc::new(profile.registry));
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let account = enroll(
        &registry.0,
        &format!("Taomni SSH {fingerprint}"),
        &format!("release_reader@127.0.0.1:{port}"),
    );
    let mut row = ssh::tests::entry(false);
    row["host"] = json!("127.0.0.1");
    row["port"] = json!(port);
    row["ssh"]["hostKeySha256"] = json!(fingerprint);
    row["ssh"]["authenticator"] = json!({"scheme":"totp-v1","accountId":account});
    let catalog = json!([row]).to_string();
    ssh::CATALOG.set(Some(catalog.clone()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(move || ssh::CATALOG.set(Some(catalog.clone())))
        .build()
        .unwrap();
    runtime.block_on(async {
        let f = Fixture::in_profile(row, SYNTHETIC, None, profile.root, profile.vault);
        let counts = Arc::new(Counts::default());
        let peer_counts = counts.clone();
        let server = tokio::spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let config = Arc::new(server::Config {
                keys: vec![key],
                ..Default::default()
            });
            for _ in 0..2 {
                let (socket, remote) = listener.accept().await.unwrap();
                assert!(remote.ip().is_loopback());
                let peer = Peer {
                    counts: peer_counts.clone(),
                    first: false,
                    prompted: false,
                    accepted: false,
                };
                let running = server::run_stream(config.clone(), socket, peer)
                    .await
                    .unwrap();
                let _closed = running.await;
            }
        });
        tokio::time::timeout(
            Duration::from_secs(60),
            exercise(&f, &registry.0, port, &counts),
        )
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(8), server)
            .await
            .unwrap()
            .unwrap();
        registry.0.shutdown().unwrap();
    });
}
