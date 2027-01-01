//! Exercise normal package admission without a workbench key, site, or port.
//! The disposable signing identity exists only in the unit-test build.
use super::*;
use crate::plugin::host::{HostProcess, HostProfileConfig};
use taomni_browser_routing::windows_release;
use taomni_profile_locks::{PluginSlug, ProfileRoot};

mod lifecycle;

fn rehearsal_root() -> PathBuf {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("qa-ui-auto-report/_local")
        .canonicalize()
        .unwrap();
    let root = PathBuf::from(std::env::var_os("TAOMNI_BROWSER_REHEARSAL").unwrap())
        .canonicalize()
        .unwrap();
    assert!(root.starts_with(&base));
    root
}

fn verified_payload() -> (VerifiedPackage, SignatureVerifier) {
    verified_at(&rehearsal_root())
}

fn verified_at(root: &Path) -> (VerifiedPackage, SignatureVerifier) {
    let proof = root.join("test-only");
    let archive = proof.join("browser.taomni-plugin");
    let detached = fs::read_to_string(proof.join("browser.minisig")).unwrap();
    let public = fs::read_to_string(proof.join("browser.pub")).unwrap();
    let verifier = SignatureVerifier::test_key(&public);
    assert!(verifier.workbench.is_none());
    assert!(
        VerifiedPackage::prepare(
            &archive,
            &detached,
            host_platform(),
            &SignatureVerifier::release_key().unwrap(),
            None
        )
        .is_err()
    );
    let package =
        VerifiedPackage::prepare(&archive, &detached, host_platform(), &verifier, None).unwrap();
    assert_eq!(package.manifest().status, PluginStatus::Stable);
    assert_eq!(
        package.manifest().permissions,
        ["fs.dataDir".to_string(), "network.egress".to_string()].into()
    );
    assert_eq!(
        package.checksums[windows_release::INDEX],
        windows_release::INDEX_SHA256
    );
    assert_eq!(package.checksums.len(), 241);
    (package, verifier)
}

fn start_host(
    config: HostProfileConfig,
    manifest: &ModuleManifest,
    directory: &Path,
) -> HostProcess {
    HostProcess::start_profiled(
        config,
        &manifest.id,
        &manifest.version,
        &directory.join(windows_release::HOST),
        directory,
        &manifest.commands.iter().cloned().collect::<Vec<_>>(),
        &manifest.permissions.iter().cloned().collect::<Vec<_>>(),
        Default::default(),
        None,
    )
    .unwrap()
}

#[test]
#[ignore = "requires the browser_rehearsal full Windows payload, never runs CEF"]
fn browser_release_install() {
    let (package, verifier) = verified_payload();
    let version = &package.manifest().version;
    let temp = tempfile::tempdir().unwrap();
    let installer = ModuleInstaller::new(temp.path().join("plugins"));
    let first = installer.stage_verified(&package).unwrap();
    let pointer = installer.activate(SLUG, version).unwrap();
    assert_eq!(pointer.active_version.as_deref(), Some(version.as_str()));
    let verify = || verify_installed_with(&first, host_platform(), &verifier);
    assert_eq!(&verify().unwrap(), package.manifest());
    let index = first.join(windows_release::INDEX);
    let bytes = fs::read(&index).unwrap();
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document.as_object().unwrap().len(), 2);
    assert_eq!(document["cef"], "158.0.7");
    assert_eq!(document["files"].as_object().unwrap().len(), 236);
    fs::write(&index, b"{}").unwrap();
    assert!(verify().is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), pointer);
    fs::write(index, bytes).unwrap();
    assert_eq!(&verify().unwrap(), package.manifest());
    println!(
        "Verified ordinary Windows release layout with a test identity {}",
        package.archive_sha256()
    );
    temp.close().unwrap();
}

#[test]
#[ignore = "explicit Windows public-network rehearsal, verified release host and isolated profile"]
fn browser_release_public() {
    use serde_json::json;
    use std::time::{Duration, Instant};

    assert_eq!(
        std::env::var("TAOMNI_QA_BROWSER_PUBLIC").as_deref(),
        Ok("1")
    );
    let (package, verifier) = verified_payload();
    let manifest = package.manifest();
    assert_eq!(
        package.checksums[windows_release::HOST],
        std::env::var("TAOMNI_BROWSER_RELEASE_HOST_SHA256").unwrap()
    );
    let temp = tempfile::tempdir().unwrap();
    let profile = ProfileRoot::prepare(&temp.path().join("com.taomni.app.qa")).unwrap();
    let generation = crate::runtime::generation::current(profile.path()).unwrap();
    let installer = ModuleInstaller::new(profile.path().join("plugins"));
    let directory = installer.stage_verified(&package).unwrap();
    installer.activate(SLUG, &manifest.version).unwrap();
    let verified = verify_installed_with(&directory, host_platform(), &verifier).unwrap();
    assert_eq!(manifest, &verified);
    let mut host = start_host(
        HostProfileConfig::new(
            profile,
            PluginSlug::parse(SLUG).unwrap(),
            generation.clone(),
        ),
        manifest,
        &directory,
    );
    let state = host.invoke("browser/state", Some(json!({}))).unwrap();
    assert_eq!(state["engine"], "ready");
    let owner = json!({
        "hostInstance":state["hostInstance"],"routeRevision":state["revision"],
        "windowInstance":uuid::Uuid::new_v4(),"surfaceId":uuid::Uuid::new_v4(),
        "identityId":state["settings"]["profile"]["defaultId"],"generation":generation.as_str()
    });
    let request =
        |url: &str| Some(json!({"owner":owner,"address":url,"tabId":"work/1","ephemeral":false}));
    assert!(
        host.invoke("browser/openPage", request("https://127.0.0.1:39188/"))
            .is_err()
    );
    let start = Instant::now();
    let ticket = host
        .invoke("browser/openPage", request("https://cn.bing.com/"))
        .unwrap();
    observe_public_document(&ticket, start);
    host.stop_confirmed(Instant::now() + Duration::from_secs(8))
        .unwrap();
    drop(host);
    let owner = installer.root().join(SLUG);
    let preferences = owner.join("data/preferences.json");
    let before = fs::read(&preferences).unwrap();
    assert!(!before.is_empty());
    installer
        .mark_uninstalled(
            SLUG,
            UninstalledModule {
                name: verified.name,
                description: verified.description,
                kind: verified.kind,
                status: verified.status,
            },
        )
        .unwrap();
    installer.remove_code_trees(SLUG).unwrap();
    assert!(installer.active_pointer(SLUG).unwrap().was_uninstalled());
    assert!(!owner.join("versions").try_exists().unwrap());
    assert!(!owner.join("runtime").try_exists().unwrap());
    assert_eq!(fs::read(&preferences).unwrap(), before);
    drop(installer);

    // After confirmed termination Windows can still be releasing a mapped
    // cache file. Only retry sharing and lock violations in this disposable
    // profile. A lingering lock, any other error or residue fails the test.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs::remove_dir_all(temp.path()) {
            Ok(()) => break,
            Err(error)
                if matches!(error.raw_os_error(), Some(32 | 33)) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => panic!("failed to remove the isolated browser profile: {error}"),
        }
    }
    assert!(!temp.path().try_exists().unwrap());
    println!("Uninstall retained preferences and isolated profile cleanup completed");
}

fn observe_public_document(ticket: &serde_json::Value, start: std::time::Instant) {
    use serde_json::json;
    use std::{net::TcpStream, time::Duration};
    use tungstenite::{Message, client::IntoClientRequest};
    let address = format!("127.0.0.1:{}", ticket["port"].as_u64().unwrap());
    let mut request = format!("ws://{address}/page")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", "http://tauri.localhost".parse().unwrap());
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(25)))
        .unwrap();
    let (mut ws, _) = tungstenite::client(request, stream).unwrap();
    assert_eq!(
        ws.read().unwrap().into_text().unwrap().as_str(),
        ticket["serverProof"].as_str().unwrap()
    );
    ws.send(Message::text(ticket["token"].as_str().unwrap()))
        .unwrap();
    assert_eq!(ws.read().unwrap(), Message::text("ready"));
    let mut seq = 0;
    let mut packet = |mut body: serde_json::Value| {
        seq += 1;
        body["sequence"] = seq.into();
        body["viewport"] = 1.into();
        Message::binary(serde_json::to_vec(&body).unwrap())
    };
    ws.send(packet(
        json!({"kind":"visibility","visible":true,"width":1000,"height":640}),
    ))
    .unwrap();
    let mut loaded = false;
    let mut painted = false;
    let mut closing = false;
    let mut received = 0u32;
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "no verified document and close"
        );
        let data = ws.read().unwrap().into_data();
        assert!(data.len() >= 28 && &data[..3] == b"TB\x01");
        let field = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        received += 1;
        assert_eq!(field(4), received);
        match data[3] {
            1 => {
                let frame = field(20);
                assert_eq!(
                    (field(12), field(16), data.len()),
                    (1000, 640, 28 + 4 * 1000 * 640)
                );
                let colors = data[28..]
                    .chunks_exact(4)
                    .step_by(23)
                    .collect::<std::collections::HashSet<_>>();
                if !painted && colors.len() >= 64 {
                    painted = true;
                    println!(
                        "Public document painted in {} ms, {} sampled colors",
                        start.elapsed().as_millis(),
                        colors.len()
                    );
                }
                ws.send(packet(json!({"kind":"ack","frame":frame})))
                    .unwrap();
            }
            2 => {
                let origin = std::str::from_utf8(&data[28..])
                    .unwrap()
                    .trim_end_matches('/');
                if !origin.is_empty() {
                    assert_eq!(origin, "https://cn.bing.com");
                    loaded = field(12) & 1 == 0;
                }
            }
            3 => {
                assert!(closing && painted && loaded);
                break;
            }
            5 => assert_eq!(field(12), 0, "navigation failed"),
            _ => panic!("unexpected surface event"),
        }
        if painted && loaded && !closing {
            ws.send(packet(json!({"kind":"close","force":false})))
                .unwrap();
            closing = true;
        }
    }
}
