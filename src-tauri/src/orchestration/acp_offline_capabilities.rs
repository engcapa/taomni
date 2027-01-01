//! Offline grants projected into a subscription. Only a configured
//! peer from the private main writer can supply its isolation mode.
use serde_json::Value;

pub(crate) const LINUX_TEXT: &str = "linux-bwrap-text-v1";
pub(crate) const LINUX_WORKSPACE: &str = "linux-bwrap-workspace-v1";
pub(crate) const MAC_TEXT: &str = "macos-wasi-text-v1";
pub(crate) const MAC_WORKSPACE: &str = "macos-wasi-workspace-v1";
pub(crate) const WINDOWS_TEXT: &str = "windows-lpac-text-v1";
pub(crate) const WINDOWS_WORKSPACE: &str = "windows-lpac-workspace-v1";

pub(crate) fn offline_capabilities(peer: Option<&Value>) -> impl Iterator<Item = String> {
    let inline = cfg!(target_os = "linux")
        && peer.is_some_and(|p| p["isolation"] == LINUX_WORKSPACE && p["inlineWorkspace"] == true);
    // The subscription supplies a configured preview only for the private
    // main writer. A workspace picker also requires the native snapshot mode.
    let workspace = inline
        || peer.is_some_and(|p| {
            p.get("inlineWorkspace").is_none()
                && (cfg!(target_os = "macos") && p["isolation"] == MAC_WORKSPACE
                    || cfg!(all(windows, target_arch = "x86_64"))
                        && p["isolation"] == WINDOWS_WORKSPACE)
        });
    (inline || cfg!(target_os = "linux") && peer.is_some_and(|p| p["isolation"] == LINUX_TEXT))
        .then_some([
            "acp.document",
            "acp.textOutput",
            "acp.textFollowup",
            "acp.contextFollowup",
            "acp.turnDocument",
            "acp.turnDocumentSeries",
        ])
        .into_iter()
        .flatten()
        .chain(
            workspace
                .then_some([
                    "acp.workspaceSnapshot",
                    "acp.turnWorkspace",
                    "acp.turnSources",
                    "acp.turnTables",
                    "acp.turnQuotedTables",
                    "acp.turnRecords",
                    "acp.turnColumns",
                    "acp.turnObjects",
                    "acp.turnJsonl",
                    "acp.turnNdjson",
                    "acp.turnTsv",
                ])
                .into_iter()
                .flatten(),
        )
        .chain(inline.then_some("acp.linuxWorkspace"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn r1968_unknown_and_inconsistent_modes_never_gain_workspace_access() {
        for peer in [
            Value::Null,
            json!({}),
            json!({"inlineWorkspace":true}),
            json!({"isolation":"unknown","inlineWorkspace":true}),
            json!({"isolation":LINUX_WORKSPACE}),
            json!({"isolation":LINUX_WORKSPACE, "inlineWorkspace":"true"}),
            json!({"isolation":MAC_WORKSPACE, "inlineWorkspace":false}),
            json!({"isolation":WINDOWS_WORKSPACE, "inlineWorkspace":null}),
        ] {
            assert_eq!(offline_capabilities(Some(&peer)).count(), 0);
        }
    }

    #[test]
    fn r1969_text_and_workspace_grants_are_distinct_and_never_repeated() {
        for mode in [
            LINUX_TEXT,
            MAC_TEXT,
            WINDOWS_TEXT,
            LINUX_WORKSPACE,
            MAC_WORKSPACE,
            WINDOWS_WORKSPACE,
        ] {
            let mut peer = json!({"isolation":mode});
            if mode == LINUX_WORKSPACE {
                peer["inlineWorkspace"] = json!(true);
            }
            let caps: Vec<_> = offline_capabilities(Some(&peer)).collect();
            let unique: std::collections::BTreeSet<_> = caps.iter().collect();
            assert_eq!(unique.len(), caps.len());
            let allowed = (cfg!(target_os = "linux") && mode == LINUX_WORKSPACE)
                || (cfg!(target_os = "macos") && mode == MAC_WORKSPACE)
                || (cfg!(all(windows, target_arch = "x86_64")) && mode == WINDOWS_WORKSPACE);
            for name in [
                "acp.workspaceSnapshot",
                "acp.turnWorkspace",
                "acp.turnSources",
                "acp.turnTables",
                "acp.turnQuotedTables",
                "acp.turnRecords",
                "acp.turnColumns",
                "acp.turnObjects",
                "acp.turnJsonl",
                "acp.turnNdjson",
                "acp.turnTsv",
            ] {
                assert_eq!(
                    caps.iter().any(|cap| cap == name),
                    allowed,
                    "{name} for {mode}"
                );
            }
        }
    }
}
