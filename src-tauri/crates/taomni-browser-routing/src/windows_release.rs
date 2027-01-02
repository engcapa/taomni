//! Native CEF 158 release contract. The independent signer also compiles this
//! file from its trusted checkout. No key, network permission or QA exception
//! is obtained from a running process, a renderer or a downloaded policy.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const PLATFORM: &str = "windows-x86_64";
pub const HOST: &str = "taomni-plugin-tao-browser.exe";
pub const FRONTEND: &str = "frontend/index.js";
pub const INDEX: &str = "cef-index.json";
// The 235 vendor files match the installed workbench. The release client
// uses deterministic source paths. The index contains no fixture endpoints.
pub const INDEX_SHA256: &str = "6c343ba765cffa9d2c50b443d56f0016650f6f3e66788e5795072203c053f1e1";
const RUNTIME_SHA256: &str = "ad91d3df6c2f3807f1f6259cfa16e837a2ef23e8cfe711efb7d4500360a0080d";

pub const TARGETS: [&str; 6] = [
    "linux-aarch64",
    "windows-aarch64",
    "linux-x86_64",
    "windows-x86_64",
    "darwin-aarch64",
    "darwin-x86_64",
];

pub fn host(platform: &str) -> &'static str {
    if platform.starts_with("windows-") {
        HOST
    } else {
        "taomni-plugin-tao-browser"
    }
}

fn stable_version(raw: &str) -> bool {
    raw.split('.').count() == 3
        && raw
            .split('.')
            .all(|v| v.parse::<u64>().is_ok_and(|n| n.to_string() == v))
}

/// Keep updates independent of the Core version for the same audited CEF
/// runtime. Normal catalog checks still enforce version and compatibility.
pub fn manifest_allowed(platform: &str, manifest: &Value) -> bool {
    let Some(version) = manifest["version"].as_str() else {
        return false;
    };
    let Some(minimum) = manifest["minCoreVersion"].as_str() else {
        return false;
    };
    let Some(description) = manifest["description"].as_str() else {
        return false;
    };
    let legacy = platform == PLATFORM && manifest["platforms"] == json!([PLATFORM]);
    if !TARGETS.contains(&platform)
        || !stable_version(version)
        || !stable_version(minimum)
        || description.trim().is_empty()
        || description.chars().any(char::is_control)
    {
        return false;
    }
    *manifest
        == json!({
            "id":"taomni-plugin-tao-browser", "slug":"tao-browser",
            "name":"Tao Browser", "description":description, "version":version,
            "minCoreVersion":minimum, "coreApiVersion":"1", "kind":"collaboration",
            "status":"stable", "platforms":if legacy {json!([PLATFORM])} else {json!(TARGETS)},
            "entry":{"host":host(platform),"frontend":FRONTEND,"protocol":1},
            "tabs":[{"kind":"tao-browser","title":"Tao Browser"}],
            "commands":["browser/state","browser/edit","browser/resolve","browser/openPage","links/open","links/claim"],
            "permissions":["fs.dataDir","network.egress"],
            "dataDir":"plugins/tao-browser","dataSchemaVersion":1,
            "backupPaths":["plugins/tao-browser/data/preferences.json"],
            "legacyTables":[],"vaultFixedKeys":[],"snapshot":"file"
        })
}

/// The signer computes the payload map before adding SHA256SUMS. The Core
/// checks the same map after independently verifying the archive and listing.
pub fn payload_allowed(files: &BTreeMap<String, String>, archived: bool) -> bool {
    if files.len() != 240 + usize::from(archived)
        || files.contains_key("SHA256SUMS") != archived
        || files.get(INDEX).map(String::as_str) != Some(INDEX_SHA256)
        || !["module.json", HOST, FRONTEND]
            .iter()
            .all(|name| files.contains_key(*name))
    {
        return false;
    }
    let mut runtime = Sha256::new();
    let mut count = 0;
    for (path, hash) in files {
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        if path.starts_with("runtime/") {
            count += 1;
            runtime.update(format!("{hash}  {path}\n").as_bytes());
        }
    }
    count == 236 && format!("{:x}", runtime.finalize()) == RUNTIME_SHA256
}

// The index and every referenced file are independently authenticated by
// the signed archive. The signer compares the SDK contents with the pinned
// upstream archive and checks the machine type before accepting the index.
pub fn payload_for_target(
    platform: &str,
    files: &BTreeMap<String, String>,
    archived: bool,
) -> bool {
    if platform == PLATFORM {
        return payload_allowed(files, archived);
    }
    if !TARGETS.contains(&platform) || files.contains_key("SHA256SUMS") != archived {
        return false;
    }
    let required = ["module.json", host(platform), FRONTEND, INDEX];
    if required.iter().any(|p| !files.contains_key(*p))
        || files.iter().any(|(p, h)| {
            h.len() != 64
                || !h.bytes().all(|c| c.is_ascii_hexdigit())
                || !(required.contains(&p.as_str())
                    || p == "SHA256SUMS"
                    || p.starts_with("runtime/"))
        })
    {
        return false;
    }
    let has = |name: &str| files.contains_key(&format!("runtime/{name}"));
    if !has("LICENSE.txt") || !has("CREDITS.html") {
        return false;
    }
    match platform {
        "windows-aarch64" => {
            files.len() == 240 + usize::from(archived)
                && has("taomni_browser.dll")
                && files.get("runtime/taomni_browser.exe").map(String::as_str)
                    == Some("a544d40f34e8c413ed4a97b501d877239ebd1e80534020837df30422610ddd65")
                && files.get("runtime/libcef.dll").map(String::as_str)
                    == Some("7e264aefe04d0a63fafe8be3039a22dc934f122b2f7bbd19e749a532c3c3d696")
        }
        "linux-aarch64" | "linux-x86_64" => {
            has("tao_browser") && has("libcef.so") && has("icudtl.dat") && !has("chrome-sandbox")
        }
        "darwin-aarch64" | "darwin-x86_64" => {
            has("tao_browser.app/Contents/MacOS/tao_browser")
                && has(
                    "tao_browser.app/Contents/Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework",
                )
                && has(
                    "tao_browser.app/Contents/Frameworks/tao_browser Helper (Renderer).app/Contents/MacOS/tao_browser Helper (Renderer)",
                )
        }
        _ => false,
    }
}
