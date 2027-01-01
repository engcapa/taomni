use super::*;
use crate::orchestration::store::OrchestrationStore;
use serde_json::json;

const WORKSPACE: &[&str] = &[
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
];

fn check(grants: &[String], eligible: bool) {
    for grant in WORKSPACE {
        assert_eq!(
            grants.iter().filter(|item| item.as_str() == *grant).count(),
            usize::from(eligible),
            "{grant}"
        );
    }
}

#[test]
fn r1966_workspace_formats_belong_only_to_the_selected_native_snapshot_mode() {
    for (isolation, allowed) in [
        (
            WINDOWS_WORKSPACE,
            cfg!(all(windows, target_arch = "x86_64")),
        ),
        (MAC_WORKSPACE, cfg!(target_os = "macos")),
        (LINUX_WORKSPACE, cfg!(target_os = "linux")),
        (WINDOWS_TEXT, false),
        (MAC_TEXT, false),
        (LINUX_TEXT, false),
    ] {
        let pin = json!({
            "name":"offline", "version":"1.0.0", "workerSha256":"1".repeat(64),
            "cliSha256":"2".repeat(64), "isolation":isolation
        });
        let mut peer = Pin::parse(&pin.to_string()).unwrap().preview();
        let grants: Vec<_> = offline_capabilities(Some(&peer)).collect();
        check(&grants, allowed);
        assert_eq!(
            grants.iter().any(|item| item == "acp.linuxWorkspace"),
            allowed && isolation == LINUX_WORKSPACE
        );
        if isolation == LINUX_WORKSPACE {
            peer.as_object_mut().unwrap().remove("inlineWorkspace");
        } else {
            peer["inlineWorkspace"] = json!(true);
        }
        check(
            &offline_capabilities(Some(&peer)).collect::<Vec<_>>(),
            false,
        );
    }
    check(&offline_capabilities(None).collect::<Vec<_>>(), false);
}

// Test the whole subscription as well as the helper. A second, fixed
// capability list must not grant workspace pickers to a text-only peer.
#[test]
fn r1967_subscription_does_not_reintroduce_workspace_grants_without_the_original_peer() {
    let store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    for (label, private) in [("main", true), ("main", false), ("other", true)] {
        let snapshot = store
            .build_snapshot_for_window("review".into(), label, private)
            .unwrap();
        let peer = &snapshot.settings["acpV2Peer"];
        let mode = peer["isolation"].as_str();
        let workspace = private
            && label == "main"
            && ((cfg!(target_os = "linux")
                && mode == Some(LINUX_WORKSPACE)
                && peer["inlineWorkspace"] == true)
                || (cfg!(target_os = "macos") && mode == Some(MAC_WORKSPACE))
                || (cfg!(all(windows, target_arch = "x86_64")) && mode == Some(WINDOWS_WORKSPACE)));
        check(&snapshot.capabilities, workspace);
    }
}
