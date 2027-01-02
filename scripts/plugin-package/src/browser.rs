//! The signer only uses the reviewed module declaration compiled from its
//! trusted checkout. A downloaded archive cannot promote a provisional module.
use super::{payload_files, windows_release as windows};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

const DECLARATION: &str = include_str!("../../../src-tauri/plugins/tao-browser/module.json");

fn matches_source(manifest: &Value, declaration: &str) -> Result<bool> {
    let mut trusted: Value = serde_json::from_str(declaration)?;
    if manifest["entry"]["host"] == windows::HOST
        && trusted["entry"]["host"] == "taomni-plugin-tao-browser"
    {
        trusted["entry"]["host"] = windows::HOST.into();
    }
    Ok(windows::TARGETS
        .iter()
        .any(|platform| windows::manifest_allowed(platform, &trusted))
        && trusted == *manifest)
}

fn check(
    payload: &Path,
    platform: &str,
    manifest: &Value,
    files: &BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        windows::payload_for_manifest(platform, manifest, files, false),
        "unexpected CEF release files or inventory"
    );
    let bytes = fs::read(payload.join("module.json"))?;
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == files["module.json"]
            && serde_json::from_slice::<Value>(&bytes)? == *manifest,
        "browser manifest changed during validation"
    );
    let host = payload.join(windows::host(platform));
    ensure!(
        fs::metadata(&host)?.len() <= 128 * 1024 * 1024,
        "unexpected browser host size"
    );
    let image = fs::read(host)?;
    let index_path = payload.join(windows::INDEX);
    ensure!(
        fs::metadata(&index_path)?.len() <= 2 * 1024 * 1024,
        "oversized CEF index"
    );
    let raw = fs::read(index_path)?;
    let index: Value = serde_json::from_slice(&raw)?;
    let indexed = index["files"]
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("missing CEF files"))?;
    let versioned = !platform.starts_with("windows-") && manifest["version"] != "0.1.0";
    let header = if versioned {
        index["schema"] == 3
            && index["platform"] == platform
            && index["cef"] == "158.0.7+g8900448+chromium-158.0.8127.108"
            && index.as_object().is_some_and(|obj| obj.len() == 4)
    } else {
        index["cef"] == "158.0.7" && index.as_object().is_some_and(|obj| obj.len() == 2)
    };
    ensure!(
        header
            && indexed.len() + 4 == files.len()
            && format!("{:x}", Sha256::digest(&raw)) == files[windows::INDEX],
        "CEF index differs from payload"
    );
    for (path, entry) in indexed {
        let key = format!("runtime/{path}");
        ensure!(
            files.get(&key).is_some_and(|hash| entry["sha256"] == *hash),
            "unknown or modified CEF resource"
        );
        let size = fs::metadata(payload.join(&key))?.len();
        ensure!(
            size > 0
                && entry["bytes"].as_u64() == Some(size)
                && entry
                    .as_object()
                    .is_some_and(|obj| obj.len() == if versioned { 3 } else { 2 })
                && (!versioned || entry["executable"].as_bool() == Some(windows::executable(path))),
            "CEF resource mismatch"
        );
    }
    ensure!(
        format!("{:x}", Sha256::digest(&image)) == files[windows::host(platform)],
        "changed host"
    );
    if platform.starts_with("windows-") {
        let pin = &files[windows::INDEX];
        ensure!(
            image.starts_with(b"MZ") && image.windows(pin.len()).any(|s| s == pin.as_bytes()),
            "browser host is not bound to the public CEF inventory"
        );
    }
    ensure!(
        fs::metadata(payload.join(windows::FRONTEND))?.len() > 0,
        "empty browser renderer"
    );
    Ok(())
}

pub(super) fn authorize(
    payload: &Path,
    platform: &str,
    manifest: &Value,
    files: &BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        matches_source(manifest, DECLARATION)?,
        "browser payload does not match the trusted stable browser declaration"
    );
    check(payload, platform, manifest, files)
}

/// No key material or signing operation is needed to diagnose an unsigned payload.
pub fn inspect_browser(payload: &Path) -> Result<Value> {
    ensure!(
        payload.is_dir() && !payload.is_symlink(),
        "invalid payload directory"
    );
    let files = payload_files(payload)?;
    let manifest: Value = serde_json::from_slice(&fs::read(payload.join("module.json"))?)?;
    check(payload, windows::PLATFORM, &manifest, &files)?;
    Ok(json!({
        "platform":windows::PLATFORM, "version":manifest["version"],
        "host":files[windows::HOST], "renderer":files[windows::FRONTEND],
        "inventory":files[windows::INDEX], "files":files.len(),
        "releaseDeclarationMatches":matches_source(&manifest,DECLARATION)?,
        "signed":false,
    }))
}

#[cfg(test)]
#[path = "browser_inventory_tests.rs"]
mod inventory_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sha256, signing::ReleaseSigner, write_payload_zip};
    use base64::{Engine, engine::general_purpose::STANDARD};

    fn example() -> Value {
        let mut value: Value = serde_json::from_str(DECLARATION).unwrap();
        value["status"] = "stable".into();
        value["platforms"] = json!(windows::TARGETS);
        value["entry"]["host"] = windows::HOST.into();
        value["permissions"] = json!(["fs.dataDir", "network.egress"]);
        value
    }

    #[test]
    fn browser_native_hosts_match_their_target() {
        for target in windows::TARGETS {
            let mut manifest = example();
            manifest["entry"]["host"] = windows::host(target).into();
            assert!(windows::manifest_allowed(target, &manifest));
            assert!(matches_source(&manifest, DECLARATION).unwrap());
            assert!(!windows::payload_for_target(
                target,
                &BTreeMap::new(),
                false
            ));
            manifest["platforms"] = json!(["linux-aarch64"]);
            assert!(!windows::manifest_allowed(target, &manifest));
        }
    }

    #[test]
    fn browser_promotion_requires_trusted_declaration_and_exact_capabilities() {
        let mut manifest = example();
        let mut source = manifest.clone();
        source["entry"]["host"] = "taomni-plugin-tao-browser".into();
        assert!(matches_source(&manifest, &source.to_string()).unwrap());
        let mut pending = source.clone();
        pending["status"] = "provisional".into();
        assert!(!matches_source(&manifest, &pending.to_string()).unwrap());
        assert!(!windows::manifest_allowed("linux-x86_64", &manifest));
        for key in ["commands", "permissions", "platforms", "backupPaths"] {
            let mut bad = manifest.clone();
            bad[key].as_array_mut().unwrap().push("unexpected".into());
            assert!(!matches_source(&bad, &bad.to_string()).unwrap());
        }
        manifest["version"] = "0.2.1-qa.1".into();
        assert!(!matches_source(&manifest, &manifest.to_string()).unwrap());
    }

    #[test]
    #[ignore = "requires a disposable full release-layout payload"]
    fn browser_rehearsal() {
        let root = std::path::PathBuf::from(std::env::var_os("TAOMNI_BROWSER_REHEARSAL").unwrap());
        sign_rehearsal(&root, &ReleaseSigner::test_key());
    }

    #[test]
    #[ignore = "requires the full reviewed Windows payload and its source revision"]
    fn browser_stable_package() {
        let root = std::path::PathBuf::from(std::env::var_os("TAOMNI_BROWSER_REHEARSAL").unwrap());
        let source = std::env::var("TAOMNI_BROWSER_REHEARSAL_COMMIT").unwrap();
        let payload = root.join("payload");
        let inspection = inspect_browser(&payload).unwrap();
        assert_eq!(inspection["releaseDeclarationMatches"], true);
        let signer = ReleaseSigner::test_key();
        let output = root.join("test-only");
        fs::create_dir(&output).unwrap();
        // Exercise the real declaration and packaging checks. Do not leave
        // test signatures with publishable names or uploadable receipts.
        let staging = tempfile::tempdir_in(&output).unwrap();
        let package = staging.path().join("archive");
        let receipt =
            crate::package(&payload, windows::PLATFORM, &package, &source, &signer).unwrap();
        assert_eq!(receipt["sourceSha"], source);
        let archive = package.join(receipt["archive"].as_str().unwrap());
        let signature = package.join(receipt["signature"].as_str().unwrap());
        assert_eq!(sha256(&archive).unwrap(), receipt["sha256"]);
        fs::rename(archive, output.join("browser.taomni-plugin")).unwrap();
        fs::rename(signature, output.join("browser.minisig")).unwrap();
        fs::write(
            output.join("browser.pub"),
            STANDARD.encode(signer.test_public_key()),
        )
        .unwrap();
        println!("Rehearsal with an ephemeral key: {receipt}");
    }

    #[test]
    #[ignore = "requires two disposable full release-layout payloads"]
    fn browser_upgrade_rehearsal() {
        let root = std::path::PathBuf::from(std::env::var_os("TAOMNI_BROWSER_REHEARSAL").unwrap());
        let signer = ReleaseSigner::test_key();
        for stage in ["initial", "upgrade"] {
            sign_rehearsal(&root.join(stage), &signer);
        }
    }

    fn sign_rehearsal(root: &Path, signer: &ReleaseSigner) {
        let payload = root.join("payload");
        let input = inspect_browser(&payload).unwrap();
        let manifest: Value =
            serde_json::from_slice(&fs::read(payload.join("module.json")).unwrap()).unwrap();
        let files = payload_files(&payload).unwrap();
        let mut damaged = files.clone();
        damaged.insert("runtime/libcef.dll".into(), "0".repeat(64));
        assert!(!windows::payload_allowed(&damaged, false));
        assert!(!windows::payload_allowed(&files, true));
        if input["releaseDeclarationMatches"] == false {
            assert!(authorize(&payload, windows::PLATFORM, &manifest, &files).is_err());
        }
        let output = root.join("test-only");
        fs::create_dir(&output).unwrap();
        let zip = output.join("browser.taomni-plugin");
        write_payload_zip(&zip, &payload, &files, |name| name == windows::HOST).unwrap();
        let digest = sha256(&zip).unwrap();
        let comment = format!(
            "id=taomni-plugin-tao-browser version={} platform={} coreApiVersion=1 sha256={digest}",
            manifest["version"].as_str().unwrap(),
            windows::PLATFORM
        );
        let signature = signer.sign(&zip, &comment).unwrap();
        let key = signer.test_public_key();
        fs::write(output.join("browser.minisig"), signature).unwrap();
        fs::write(output.join("browser.pub"), STANDARD.encode(key)).unwrap();
        println!("Test identity only. Archive SHA-256 {digest}");
    }
}
