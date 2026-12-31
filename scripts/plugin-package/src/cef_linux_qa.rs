//! Test-only handoff to Linux CEF QA. Do not load the module, use a release
//! signer, generate catalog metadata, or let a manifest add executables.

use super::*;
use std::os::unix::fs::MetadataExt;

const HOST: &str = "runtime/taomni_cef_host_qa";
const CLIENT: &str = "runtime/taomni_cef_qa";
const INDEX: &str = "qa-inventory.json";
// Match the review pins in the Linux QA installer. Only one literal
// QA manifest is accepted for each half of this experiment.
const INVENTORY: &str = "3b22cefb84258db9fa2432440874a0b74ea1288c0638d2ee138f8588ef1e7334";
const BASE: &str = "516463f767e0809a4ab923a511b4f4e64e91700a66a8b388d4d020823fc63f5c";
const UPDATE: &str = "abed6928fde2fe284ce813d2077cbb945ea3a48877dc1d86413ac70f9869c96e";

fn private_dir(path: &Path, uid: u32) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        uid != 0
            && meta.is_dir()
            && meta.uid() == uid
            && meta.mode() & 0o7777 == 0o700
            && fs::canonicalize(path)? == path,
        "expected private QA directory"
    );
    Ok(())
}

fn exact_layout(payload: &Path, manifest: &str) -> Result<BTreeMap<String, String>> {
    let files = payload_files(payload)?;
    ensure!(
        files.len() == 236
            && files.get(INDEX).map(String::as_str) == Some(INVENTORY)
            && files.get("module.json").map(String::as_str) == Some(manifest),
        "not a reviewed Linux QA payload"
    );
    let index: Value = serde_json::from_slice(&fs::read(payload.join(INDEX))?)?;
    let runtime = index["files"].as_object().context("no inventory")?;
    ensure!(
        runtime.len() == 234 && files.contains_key(HOST) && files.contains_key(CLIENT),
        "unexpected runtime layout"
    );
    for (relative, row) in runtime {
        let name = format!("runtime/{relative}");
        let hash = files.get(&name).context("runtime entry missing")?;
        let meta = fs::symlink_metadata(payload.join(name))?;
        ensure!(
            meta.is_file()
                && meta.nlink() == 1
                && row["sha256"] == *hash
                && row["bytes"].as_u64() == Some(meta.len()),
            "runtime entry changed"
        );
    }
    Ok(files)
}

fn pair(path: &str) -> bool {
    matches!(path, HOST | CLIENT)
}

#[test]
#[ignore = "requires an isolated, reviewed Linux CEF QA payload"]
fn write_reviewed_archives() -> Result<()> {
    let nonce = std::env::var("TAOMNI_CEF_QA_RUN")?;
    ensure!(
        nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
        "QA nonce"
    );
    let root = Path::new("/tmp").join(format!("taomni-cef-qa-{nonce}"));
    let uid = fs::metadata("/proc/self")?.uid();
    private_dir(&root, uid)?;
    let payload = root.join("payload");
    private_dir(&payload, uid)?;
    for (name, manifest) in [("test", BASE), ("next", UPDATE)] {
        if name == "next" {
            // Both manifests have fixed hashes. Do not read paths from either.
            fs::rename(root.join("update.json"), payload.join("module.json"))?;
        }
        let files = exact_layout(&payload, manifest)?;
        let archive = root.join(format!("{name}.taomni-plugin"));
        write_payload_zip(&archive, &payload, &files, pair)?;
        println!("TAOMNI_CEF_QA_DEFLATED {name} {}", sha256(&archive)?);
    }
    Ok(())
}

#[test]
fn release_signer_refuses_a_disposable_runtime_before_publication() {
    for reserved in [
        HOST,
        CLIENT,
        "runtime/TAOMNI_CEF_QA.exe",
        "runtime/taomni_cef_host_qa.exe",
        INDEX,
    ] {
        let temp = tempfile::tempdir().unwrap();
        let payload = temp.path().join("input");
        fs::create_dir_all(payload.join("runtime")).unwrap();
        fs::write(
            payload.join("module.json"),
            serde_json::to_vec(&json!({
                "slug":"tao-browser", "id":"taomni-plugin-tao-browser", "version":"1.0.0",
                "coreApiVersion":"1", "platforms":["linux-x86_64"], "entry":{"host":"host"}
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(payload.join("host"), b"inert").unwrap();
        fs::write(payload.join(reserved), b"inert").unwrap();
        let output = temp.path().join("output");
        let error = package(
            &payload,
            "linux-x86_64",
            &output,
            &"a".repeat(40),
            &ReleaseSigner::test_key(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("disposable CEF QA"));
        assert!(!output.exists());
    }
}

#[test]
fn only_exact_pair_is_executable_in_the_qa_writer() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let payload = temp.path().join("input");
    fs::create_dir_all(payload.join("runtime"))?;
    let names = [
        HOST,
        CLIENT,
        INDEX,
        "runtime/libcef.so",
        "runtime/taomni_cef_qa.other",
    ];
    for name in names {
        fs::write(payload.join(name), b"inert")?;
    }
    assert!(exact_layout(&payload, BASE).is_err());
    let files = payload_files(&payload)?;
    let output = temp.path().join("pair.zip");
    write_payload_zip(&output, &payload, &files, pair)?;
    assert!(write_payload_zip(&output, &payload, &files, pair).is_err());
    let mut archive = zip::ZipArchive::new(File::open(output)?)?;
    for name in names.into_iter().chain(["SHA256SUMS"]) {
        let mode = archive.by_name(name)?.unix_mode().unwrap() & 0o7777;
        assert_eq!(
            mode,
            if [HOST, CLIENT].contains(&name) {
                0o755
            } else {
                0o644
            }
        );
    }
    Ok(())
}
