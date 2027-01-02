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

const MAC_ROOT: &str = "taomni_browser.app/Contents/";
const MAC_FRAMEWORK: &str =
    "taomni_browser.app/Contents/Frameworks/Chromium Embedded Framework.framework/";
const MAC_HELPERS: [&str; 5] = ["", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)"];

fn mac_helper(suffix: &str) -> String {
    format!("{MAC_ROOT}Frameworks/taomni_browser Helper{suffix}.app/Contents/")
}

/// These paths are relative to runtime/. The archive writer and signed index
/// verifier must agree, even after an upload has cleared the Unix mode bits.
pub fn executable(name: &str) -> bool {
    if matches!(
        name,
        "taomni_browser" | "taomni_browser.app/Contents/MacOS/taomni_browser"
    ) {
        return true;
    }
    if let Some(resource) = name.strip_prefix(MAC_FRAMEWORK) {
        return resource == "Versions/A/Chromium Embedded Framework"
            || (resource.starts_with("Versions/A/Libraries/") && resource.ends_with(".dylib"));
    }
    name.starts_with(MAC_ROOT)
        && MAC_HELPERS.iter().any(|suffix| {
            name == format!("{}MacOS/taomni_browser Helper{suffix}", mac_helper(suffix))
        })
}

/// A trusted V2 rollback still uses the flat framework and old executable
/// name. Do not allow an older runtime under a V3 declaration or vice versa.
pub fn payload_for_manifest(
    platform: &str,
    manifest: &Value,
    files: &BTreeMap<String, String>,
    archived: bool,
) -> bool {
    if !manifest_allowed(platform, manifest) || !payload_for_target(platform, files, archived) {
        return false;
    }
    let legacy = manifest["version"] == "0.1.0";
    match platform {
        "linux-aarch64" | "linux-x86_64" => legacy == files.contains_key("runtime/tao_browser"),
        "darwin-aarch64" | "darwin-x86_64" => {
            legacy == files.contains_key("runtime/tao_browser.app/Contents/MacOS/tao_browser")
        }
        _ => true,
    }
}

fn linux_layout(files: &BTreeMap<String, String>) -> bool {
    const NAMES: &str = "5ddc2f912f5b8635b8301eb3987f1aade0df75455a55508d6bd128f9ab4adafc";
    let mut names = Sha256::new();
    let mut count = 0;
    for name in files.keys().filter_map(|key| key.strip_prefix("runtime/")) {
        names.update(name.as_bytes());
        names.update(b"\n");
        count += 1;
    }
    count == 232 && format!("{:x}", names.finalize()) == NAMES
}

fn mac_layout(files: &BTreeMap<String, String>) -> bool {
    let has = |name: &str| files.contains_key(&format!("runtime/{name}"));
    let sealed = |prefix: &str| {
        has(&format!("{prefix}Info.plist")) && has(&format!("{prefix}_CodeSignature/CodeResources"))
    };
    // The four aliases are reconstructed at launch, never archived. Reject
    // flat duplicates, foreign helpers and mixed generation paths here.
    files
        .keys()
        .filter_map(|key| key.strip_prefix("runtime/"))
        .all(|name| {
            if let Some(resource) = name.strip_prefix(MAC_FRAMEWORK) {
                return resource.starts_with("Versions/A/");
            }
            if let Some(component) = name.strip_prefix("taomni_browser.app/Contents/Frameworks/") {
                return MAC_HELPERS.iter().any(|suffix| {
                    component.starts_with(&format!("taomni_browser Helper{suffix}.app/Contents/"))
                });
            }
            matches!(name, "LICENSE.txt" | "CREDITS.html") || name.starts_with(MAC_ROOT)
        })
        && sealed(MAC_ROOT)
        && has(&format!("{MAC_ROOT}MacOS/taomni_browser"))
        && has(&format!(
            "{MAC_FRAMEWORK}Versions/A/Chromium Embedded Framework"
        ))
        && has(&format!(
            "{MAC_FRAMEWORK}Versions/A/_CodeSignature/CodeResources"
        ))
        && MAC_HELPERS.iter().all(|suffix| {
            let prefix = mac_helper(suffix);
            sealed(&prefix) && has(&format!("{prefix}MacOS/taomni_browser Helper{suffix}"))
        })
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
            has("libcef.so")
                && has("icudtl.dat")
                && !has("chrome-sandbox")
                && if has("tao_browser") {
                    !has("taomni_browser")
                } else {
                    linux_layout(files)
                }
        }
        "darwin-aarch64" | "darwin-x86_64" => {
            if !has("tao_browser.app/Contents/MacOS/tao_browser") {
                return mac_layout(files);
            }
            !files
                .keys()
                .any(|path| path.starts_with("runtime/taomni_browser.app/"))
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
