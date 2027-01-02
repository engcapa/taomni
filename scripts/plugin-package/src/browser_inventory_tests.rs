//! Archive validation only. Apple signing and architecture checks run on the native signer.
use super::*;
use crate::{package, sha256, signing::ReleaseSigner};

fn write(root: &Path, name: &str, bytes: &[u8]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn payload(root: &Path, platform: &str) -> (Value, Value) {
    let manifest: Value = serde_json::from_str(DECLARATION).unwrap();
    write(root, "module.json", DECLARATION.as_bytes());
    write(root, windows::host(platform), b"module host");
    write(root, windows::FRONTEND, b"module renderer");

    let app = "taomni_browser.app/Contents";
    let helpers = format!("{app}/Frameworks");
    let framework = format!("{helpers}/Chromium Embedded Framework.framework/Versions/A");
    let mut paths = vec![
        "LICENSE.txt".to_owned(),
        "CREDITS.html".to_owned(),
        format!("{app}/Info.plist"),
        format!("{app}/MacOS/taomni_browser"),
        format!("{app}/_CodeSignature/CodeResources"),
        format!("{framework}/Chromium Embedded Framework"),
        format!("{framework}/Libraries/libEGL.dylib"),
        format!("{framework}/Resources/Info.plist"),
        format!("{framework}/_CodeSignature/CodeResources"),
    ];
    for suffix in ["", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)"] {
        let name = format!("taomni_browser Helper{suffix}");
        let helper = format!("{helpers}/{name}.app/Contents");
        paths.push(format!("{helper}/Info.plist"));
        paths.push(format!("{helper}/MacOS/{name}"));
        paths.push(format!("{helper}/_CodeSignature/CodeResources"));
    }
    let diagnostic = paths
        .iter()
        .filter(|p| p.starts_with(app) && !p.starts_with(&framework))
        .map(|path| format!("diagnostic/{path}"))
        .collect::<Vec<_>>();
    paths.extend(diagnostic);
    let mut entries = BTreeMap::new();
    for path in paths {
        let name = format!("runtime/{path}");
        write(root, &name, b"data");
        let executable = path.contains("/MacOS/")
            || path.ends_with(".dylib")
            || path.ends_with("/Chromium Embedded Framework");
        entries.insert(
            path,
            json!({"bytes":4,"sha256":sha256(&root.join(&name)).unwrap(),"executable":executable}),
        );
    }
    let index = json!({
        "schema":3,
        "platform":platform,
        "cef":"158.0.7+g8900448+chromium-158.0.8127.108",
        "files":entries,
    });
    write(root, windows::INDEX, &serde_json::to_vec(&index).unwrap());
    (manifest, index)
}

#[test]
fn final_archive_preserves_only_the_declared_executable_bits() {
    for platform in ["darwin-x86_64", "darwin-aarch64"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("payload");
        let output = temp.path().join("out");
        let (_, index) = payload(&root, platform);
        let receipt = package(
            &root,
            platform,
            &output,
            &"a".repeat(40),
            &ReleaseSigner::test_key(),
        )
        .unwrap();
        let path = output.join(receipt["archive"].as_str().unwrap());
        let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        for (name, entry) in index["files"].as_object().unwrap() {
            let member = archive.by_name(&format!("runtime/{name}")).unwrap();
            assert_eq!(
                member.unix_mode().unwrap() & 0o111 != 0,
                entry["executable"]
            );
        }
    }
}

#[test]
fn signer_refuses_wrong_platform_schema_mode_size_and_extra_endpoints() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let platform = "darwin-aarch64";
    let (manifest, index) = payload(root, platform);
    let valid = payload_files(root).unwrap();
    authorize(root, platform, &manifest, &valid).unwrap();
    for (key, value) in [
        ("/platform", json!("darwin-x86_64")),
        ("/schema", json!(2)),
        ("/cef", json!("158.0.7")),
        ("/files/LICENSE.txt/bytes", json!(0)),
        ("/files/LICENSE.txt/executable", json!(true)),
        ("/files/LICENSE.txt/sha256", json!("0".repeat(64))),
    ] {
        let mut bad = index.clone();
        *bad.pointer_mut(key).unwrap() = value;
        write(root, windows::INDEX, &serde_json::to_vec(&bad).unwrap());
        assert!(authorize(root, platform, &manifest, &payload_files(root).unwrap()).is_err());
    }
    let mut extra = index;
    extra["proxy"] = 39187.into();
    write(root, windows::INDEX, &serde_json::to_vec(&extra).unwrap());
    assert!(authorize(root, platform, &manifest, &payload_files(root).unwrap()).is_err());
}

#[test]
fn rollback_does_not_admit_a_mixed_or_relabelled_runtime() {
    let temp = tempfile::tempdir().unwrap();
    let platform = "darwin-x86_64";
    let (current, _) = payload(temp.path(), platform);
    let files = payload_files(temp.path()).unwrap();
    let mut old = current.clone();
    old["version"] = "0.1.0".into();
    old["minCoreVersion"] = "0.6.15".into();
    assert!(!windows::payload_for_manifest(
        platform, &old, &files, false
    ));
    let mut archived = files.clone();
    archived.insert("SHA256SUMS".into(), "a".repeat(64));
    assert!(windows::payload_for_manifest(
        platform, &current, &archived, true
    ));
    let mut legacy = files.clone();
    legacy.retain(|path, _| {
        !path.starts_with("runtime/taomni_browser.app/") && !path.starts_with("runtime/diagnostic/")
    });
    for name in [
        "MacOS/tao_browser",
        "Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework",
        "Frameworks/tao_browser Helper (Renderer).app/Contents/MacOS/tao_browser Helper (Renderer)",
    ] {
        legacy.insert(
            format!("runtime/tao_browser.app/Contents/{name}"),
            "a".repeat(64),
        );
    }
    assert!(windows::payload_for_manifest(
        platform, &old, &legacy, false
    ));
    assert!(!windows::payload_for_manifest(
        platform, &current, &legacy, false
    ));
    legacy.extend(files.clone());
    assert!(!windows::payload_for_manifest(
        platform, &old, &legacy, false
    ));
    for path in files.keys().filter(|p| p.ends_with("/CodeResources")) {
        let mut bad = files.clone();
        bad.remove(path);
        assert!(!windows::payload_for_manifest(
            platform, &current, &bad, false
        ));
    }
}

#[test]
fn signed_apps_must_have_disjoint_roles_and_one_framework() {
    let temp = tempfile::tempdir().unwrap();
    let platform = "darwin-aarch64";
    let (manifest, _) = payload(temp.path(), platform);
    let files = payload_files(temp.path()).unwrap();
    for path in files
        .keys()
        .filter(|p| p.starts_with("runtime/diagnostic/"))
    {
        let mut incomplete = files.clone();
        incomplete.remove(path);
        assert!(!windows::payload_for_manifest(
            platform,
            &manifest,
            &incomplete,
            false
        ));
    }
    for path in [
        "taomni_browser.app/Contents/MacOS/extra",
        "diagnostic/taomni_browser.app/Contents/Frameworks/Chromium Embedded Framework.framework/Versions/A/Chromium Embedded Framework",
        "diagnostic/taomni_browser.app/Contents/MacOS/taomni_browser Helper",
        "taomni_browser.app/Contents/Frameworks/Chromium Embedded Framework.framework/Versions/Current",
    ] {
        let mut extra = files.clone();
        extra.insert(format!("runtime/{path}"), "a".repeat(64));
        assert!(!windows::payload_for_manifest(
            platform, &manifest, &extra, false
        ));
    }
}
