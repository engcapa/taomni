//! Windows CEF 158 release contract. The independent signer also compiles this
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
pub const INDEX_SHA256: &str = "180d8efaa44d1a5444f90273ad894acb74c1667952a4627e293c2a1803cecf71";
const RUNTIME_SHA256: &str = "3df716bd87fadcdbf627a2242a97d7d1cf3f9c0a7f1c8cfc55f3f9ff0edff420";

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
    if platform != PLATFORM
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
            "status":"stable", "platforms":[PLATFORM],
            "entry":{"host":HOST,"frontend":FRONTEND,"protocol":1},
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
