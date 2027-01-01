//! The *host* opts into one ACP v2 peer. A task may select the protocol,
//! never an executable, transport flag, digest or claimed program version.
use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Pin {
    pub name: String,
    pub version: String,
    pub(super) worker_sha256: String,
    pub(super) cli_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    isolation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_resume: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resident_resume: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "background_opt_in"
    )]
    background_resume: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "background_opt_in"
    )]
    background_history_resume: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "background_opt_in"
    )]
    background_tree_resume: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "background_opt_in"
    )]
    background_tree_history_resume: Option<bool>,
}

// Absent preserves the old binding. An explicit null must not be
// silently reinterpreted as a different review scope.
fn background_opt_in<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(value).map(Some)
}

#[path = "acp_text_plan.rs"]
pub(super) mod text_plan;

const LINUX_TEXT: &str = "linux-bwrap-text-v1";
const LINUX_WORKSPACE: &str = "linux-bwrap-workspace-v1";
const MAC_TEXT: &str = "macos-wasi-text-v1";
const MAC_WORKSPACE: &str = "macos-wasi-workspace-v1";
const WINDOWS_TEXT: &str = "windows-lpac-text-v1";
const WINDOWS_WORKSPACE: &str = "windows-lpac-workspace-v1";

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.acpVersionMismatch",
    )
}

fn label(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'+'))
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn offline_capabilities(peer: Option<&Value>) -> impl Iterator<Item = String> {
    let workspace = cfg!(target_os = "linux")
        && peer.is_some_and(|p| p["isolation"] == LINUX_WORKSPACE && p["inlineWorkspace"] == true);
    (workspace || cfg!(target_os = "linux") && peer.is_some_and(|p| p["isolation"] == LINUX_TEXT))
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
                    "acp.turnRecords",
                    "acp.turnJsonl",
                    "acp.turnTsv",
                    "acp.linuxWorkspace",
                ])
                .into_iter()
                .flatten(),
        )
        .map(str::to_owned)
}

pub(super) fn offline(agent: &str) -> bool {
    requested(agent)
        && (cfg!(any(windows, target_os = "macos"))
            || Pin::configured().is_ok_and(|pin| pin.linux_text()))
}

pub(super) fn requested(agent: &str) -> bool {
    let agent = agent.trim().to_ascii_lowercase();
    agent == "acp-v2" || agent.starts_with("acp-v2:")
}

pub(super) fn check_approval(
    store: &super::store::OrchestrationStore,
    run: &str,
    agent: &str,
) -> Result<(), OrchestrationError> {
    if !requested(agent) {
        return Ok(());
    }
    let pin = Pin::configured()?;
    pin.verify_plan(store, run, agent)
}

pub(super) fn check_claim(
    store: &super::store::OrchestrationStore,
    task: &str,
    agent: &str,
) -> Result<(), OrchestrationError> {
    if !requested(agent) {
        return Ok(());
    }
    let pin = Pin::configured()?;
    if pin.text_only() {
        return pin.verify_text_plan(store, task, agent);
    }
    let valid:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND agent_id=?2 AND
          ((json_type(spec_json,'$.acpPeerRef') IS NULL AND json_type(spec_json,'$.approvedAtMs') IS NULL)
            OR json_extract(spec_json,'$.acpPeerRef')=?3))",
        rusqlite::params![task,agent,pin.binding()],|r|r.get(0)
    ).map_err(|_|unavailable())?;
    if !valid {
        return Err(unavailable());
    }
    Ok(())
}

impl Pin {
    pub(super) fn active_resume(&self) -> bool {
        cfg!(target_os = "linux") && self.active_resume == Some(true) && self.isolation.is_none()
    }

    pub(super) fn resident_resume(&self) -> bool {
        self.active_resume() && self.resident_resume == Some(true)
    }

    pub(super) fn background_resume(&self) -> bool {
        self.active_resume() && self.background_resume == Some(true)
    }

    pub(super) fn background_history_resume(&self) -> bool {
        self.background_resume() && self.background_history_resume == Some(true)
    }

    pub(super) fn background_tree_resume(&self) -> bool {
        self.background_resume()
            && self.background_tree_resume == Some(true)
            && self.background_history_resume.is_none()
    }

    pub(super) fn background_tree_history_resume(&self) -> bool {
        self.background_tree_resume() && self.background_tree_history_resume == Some(true)
    }

    pub(super) fn text_only(&self) -> bool {
        self.linux_text()
            || self.mac_text()
            || self.isolation.as_deref() == Some(WINDOWS_TEXT)
            || self.windows_workspace()
    }

    pub(super) fn linux_text(&self) -> bool {
        self.isolation.as_deref() == Some(LINUX_TEXT) || self.linux_workspace()
    }

    pub(super) fn linux_workspace(&self) -> bool {
        self.isolation.as_deref() == Some(LINUX_WORKSPACE)
    }

    pub(super) fn windows_workspace(&self) -> bool {
        self.isolation.as_deref() == Some(WINDOWS_WORKSPACE)
    }

    pub(super) fn mac_text(&self) -> bool {
        self.isolation.as_deref() == Some(MAC_TEXT) || self.mac_workspace()
    }

    pub(super) fn mac_workspace(&self) -> bool {
        self.isolation.as_deref() == Some(MAC_WORKSPACE)
    }

    pub(super) fn workspace_snapshot(&self) -> bool {
        self.windows_workspace() || self.mac_workspace() || self.linux_workspace()
    }

    pub(super) fn preview(&self) -> Value {
        let mut result =
            serde_json::json!({"name":self.name,"version":self.version,"peerRef":self.binding()});
        if self.active_resume() {
            result["activeResume"] = serde_json::json!(true);
            if self.background_resume() {
                result["backgroundResume"] = serde_json::json!(true);
            }
            if self.background_tree_history_resume() {
                result["backgroundTreeHistoryResume"] = serde_json::json!(true);
            }
            if self.background_tree_resume() {
                result["backgroundTreeResume"] = serde_json::json!(true);
            }
            if self.background_history_resume() {
                result["backgroundHistoryResume"] = serde_json::json!(true);
            }
            if self.resident_resume() {
                result["residentResume"] = serde_json::json!(true);
            }
        }
        if self.text_only() {
            result["isolation"] = serde_json::json!(self.isolation);
            if self.linux_workspace() {
                result["inlineWorkspace"] = serde_json::json!(true);
            }
        }
        result
    }

    pub(super) fn for_plan(
        agent: &str,
        options: &[String],
    ) -> Result<Option<Self>, OrchestrationError> {
        if !requested(agent) {
            return Ok(None);
        }
        let pin = Self::configured()?;
        pin.check_options(agent, options)?;
        Ok(Some(pin))
    }

    fn check_options(&self, agent: &str, options: &[String]) -> Result<(), OrchestrationError> {
        if self.text_only() && (agent != "acp-v2" || !options.is_empty()) {
            return Err(unavailable());
        }
        Ok(())
    }

    fn check_text_task(
        &self,
        store: &super::store::OrchestrationStore,
        task: &str,
        agent: &str,
    ) -> Result<(), OrchestrationError> {
        self.check_options(agent, &[])?;
        let ok: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks t JOIN runs r ON r.id=t.run_id
             WHERE t.id=?1 AND t.agent_id=?2 AND r.lead_agent=?2 AND t.role='worker'
                AND t.parent_task_id IS NULL
                AND json_extract(t.spec_json,'$.acpPeerRef')=?3
                AND json_extract(t.spec_json,'$.planOnly')=0
                AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
                AND json_type(t.spec_json,'$.approvedAtMs')='integer'
                AND json_type(t.spec_json,'$.modelId') IS NULL
                AND json_extract(t.spec_json,'$.phase')='analyze'
                AND json_array_length(t.requested_scope_json)=1
                AND json_extract(t.requested_scope_json,'$[0]')='worktree:read'
                AND NOT EXISTS(SELECT 1 FROM tasks o WHERE o.run_id=t.run_id AND o.id!=t.id))",
                rusqlite::params![task, agent, self.binding()],
                |r| r.get(0),
            )
            .map_err(|_| unavailable())?;
        if !ok {
            return Err(unavailable());
        }
        Ok(())
    }

    fn verify_plan(
        &self,
        store: &super::store::OrchestrationStore,
        run: &str,
        agent: &str,
    ) -> Result<(), OrchestrationError> {
        let valid:bool=store.conn.query_row(
            "SELECT COUNT(*)>0 AND SUM(CASE WHEN json_extract(spec_json,'$.acpPeerRef')=?3 THEN 1 ELSE 0 END)=COUNT(*)
             FROM tasks WHERE run_id=?1 AND agent_id=?2 AND json_extract(spec_json,'$.planOnly')=1",
            rusqlite::params![run,agent,self.binding()],|r|r.get(0)
        ).map_err(|_|unavailable())?;
        if !valid {
            return Err(unavailable());
        }
        Ok(())
    }

    fn parse(input: &str) -> Result<Self, OrchestrationError> {
        if input.len() > 1024 {
            return Err(unavailable());
        }
        let value: Self = serde_json::from_str(input).map_err(|_| unavailable())?;
        if !label(&value.name)
            || !label(&value.version)
            || !digest(&value.worker_sha256)
            || !digest(&value.cli_sha256)
            || value.worker_sha256 == value.cli_sha256
            || value.isolation.is_some() && !value.text_only()
            || value.active_resume.is_some()
                && (value.active_resume != Some(true) || value.isolation.is_some())
            || value.resident_resume.is_some()
                && (value.resident_resume != Some(true) || value.active_resume != Some(true))
            || value.background_resume.is_some()
                && (value.background_resume != Some(true) || value.active_resume != Some(true))
            || value.background_history_resume.is_some()
                && (value.background_history_resume != Some(true)
                    || value.background_resume != Some(true))
            || value.background_tree_resume.is_some()
                && (value.background_tree_resume != Some(true)
                    || value.background_resume != Some(true)
                    || value.background_history_resume.is_some())
            || value.background_tree_history_resume.is_some()
                && (value.background_tree_history_resume != Some(true)
                    || value.background_tree_resume != Some(true))
            || value.worker_sha256.bytes().all(|b| b == b'0')
            || value.cli_sha256.bytes().all(|b| b == b'0')
        {
            return Err(unavailable());
        }
        Ok(value)
    }

    pub(super) fn configured() -> Result<Self, OrchestrationError> {
        let path = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
        let pin =
            Self::parse(&std::env::var("TAOMNI_ORCH_ACP_V2_PIN").map_err(|_| unavailable())?)?;
        if !Path::new(&path).is_absolute() || !pin.supported() {
            return Err(unavailable());
        }
        Ok(pin)
    }

    fn supported(&self) -> bool {
        if self.text_only() {
            let native = if self.linux_text() {
                cfg!(target_os = "linux")
            } else if self.mac_text() {
                cfg!(target_os = "macos")
            } else {
                cfg!(all(windows, target_arch = "x86_64"))
            };
            native && std::env::var("TAOMNI_ORCH_PROVIDER_NETWORK").as_deref() != Ok("allow")
        } else {
            cfg!(target_os = "linux")
        }
    }

    pub(super) fn verify_info(&self, res: &Value) -> Result<(), OrchestrationError> {
        if res["info"]["name"] != self.name
            || res["info"]["version"] != self.version
            || res["protocolVersion"] != 2
            || !res["capabilities"]["session"].is_object()
        {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(super) fn binding(&self) -> String {
        use sha2::{Digest, Sha256};
        let peer = serde_json::json!(["taomni.acp.v2.binding.v1", self]);
        hex::encode(Sha256::digest(peer.to_string()))
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Mount<'a> {
    pub pin: Pin,
    program: &'a Path,
    cli: &'a Path,
}

#[cfg(target_os = "linux")]
impl<'a> Mount<'a> {
    pub(super) fn resolve(
        agent: Option<&str>,
        provider: &str,
        program: &'a Path,
        cli: Option<&'a Path>,
        root: &Path,
        profile: &Path,
    ) -> Result<Option<Self>, OrchestrationError> {
        if !requested(agent.unwrap_or_default()) {
            return Ok(None);
        }
        let pin = Pin::configured()?;
        let cli = cli.ok_or_else(unavailable)?;
        let configured = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
        let mount = Path::new("/run/taomni");
        if pin.text_only()
            || provider != "acp"
            || program != Path::new(&configured)
            || [root, profile, program, cli]
                .iter()
                .any(|p| p.starts_with(mount) || mount.starts_with(p))
            || super::model_gateway::fingerprint(cli)? != pin.cli_sha256
            || super::model_gateway::fingerprint(program)? != pin.worker_sha256
        {
            return Err(unavailable());
        }
        Ok(Some(Self { pin, program, cli }))
    }

    pub(super) fn attach(&self, cmd: &mut tokio::process::Command) {
        cmd.arg("--ro-bind")
            .arg(self.program)
            .arg("/run/taomni/provider")
            .arg("--")
            .arg(self.cli)
            .arg("--taomni-verified-worker-v1")
            .arg("acp-v2")
            .arg(&self.pin.worker_sha256);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn pin() -> Value {
        json!({"name":"demo.agent","version":"1.0.2-beta+3","workerSha256":"a".repeat(64),"cliSha256":"b".repeat(64)})
    }

    #[test]
    fn r1001_linux_workspace_requires_the_exact_separate_pin_and_private_capabilities() {
        let mut data = pin();
        data["isolation"] = json!(LINUX_WORKSPACE);
        let grouped = Pin::parse(&data.to_string()).unwrap();
        assert!(grouped.linux_text() && grouped.linux_workspace() && grouped.workspace_snapshot());
        assert!(!grouped.windows_workspace() && !grouped.mac_text());
        assert_eq!(grouped.preview()["inlineWorkspace"], true);
        let mut implicit = grouped.preview();
        implicit.as_object_mut().unwrap().remove("inlineWorkspace");
        assert_eq!(offline_capabilities(Some(&implicit)).count(), 0);
        let mut private: Vec<_> = offline_capabilities(Some(&grouped.preview())).collect();
        // Check every grant, including duplicates, without relying on wire order.
        let mut expected = vec![
            "acp.document",
            "acp.textOutput",
            "acp.textFollowup",
            "acp.contextFollowup",
            "acp.turnDocument",
            "acp.turnDocumentSeries",
            "acp.linuxWorkspace",
            "acp.workspaceSnapshot",
            "acp.turnWorkspace",
            "acp.turnSources",
            "acp.turnTables",
            "acp.turnRecords",
            "acp.turnJsonl",
            "acp.turnTsv",
        ];
        private.sort_unstable();
        expected.sort_unstable();
        if cfg!(target_os = "linux") {
            assert_eq!(private, expected);
        } else {
            assert!(private.is_empty());
        }
        for prior in [LINUX_TEXT, WINDOWS_WORKSPACE, MAC_WORKSPACE] {
            data["isolation"] = json!(prior);
            let other = Pin::parse(&data.to_string()).unwrap();
            assert!(!other.linux_workspace());
            assert_ne!(grouped.binding(), other.binding());
        }
        data["isolation"] = json!(LINUX_WORKSPACE);
        data["activeResume"] = json!(true);
        assert!(Pin::parse(&data.to_string()).is_err());
        assert!(
            grouped
                .check_options("acp-v2", &["--directory".into()])
                .is_err()
        );
    }

    #[test]
    fn r941_linux_text_requires_explicit_isolation_without_resumption_or_launch_options() {
        let mut input = pin();
        let regular = Pin::parse(&input.to_string()).unwrap();
        input["isolation"] = json!(LINUX_TEXT);
        let text = Pin::parse(&input.to_string()).unwrap();
        assert!(text.linux_text() && text.text_only() && !text.workspace_snapshot());
        assert_ne!(text.binding(), regular.binding());
        assert_eq!(text.preview()["isolation"], LINUX_TEXT);
        assert!(text.check_options("acp-v2", &[]).is_ok());
        assert!(text.check_options("acp-v2:alias", &[]).is_err());
        assert!(text.check_options("acp-v2", &["--model".into()]).is_err());
        for key in [
            "activeResume",
            "residentResume",
            "backgroundResume",
            "backgroundTreeResume",
        ] {
            let mut other = input.clone();
            other[key] = json!(true);
            assert!(Pin::parse(&other.to_string()).is_err());
        }
        input["isolation"] = json!("linux-bwrap-text-v2");
        assert!(Pin::parse(&input.to_string()).is_err());
    }

    #[test]
    fn r941_linux_output_controls_only_cover_the_text_pin_in_a_private_subscription() {
        let mut input = pin();
        let peer = Pin::parse(&input.to_string()).unwrap();
        assert_eq!(offline_capabilities(None).count(), 0);
        assert_eq!(offline_capabilities(Some(&peer.preview())).count(), 0);
        for (kind, supported) in [
            (WINDOWS_TEXT, false),
            (MAC_TEXT, false),
            (LINUX_TEXT, cfg!(target_os = "linux")),
        ] {
            input["isolation"] = json!(kind);
            let peer = Pin::parse(&input.to_string()).unwrap();
            let caps: Vec<_> = offline_capabilities(Some(&peer.preview())).collect();
            assert_eq!(caps.len(), if supported { 6 } else { 0 });
            assert!(!caps.iter().any(|v| v == "acp.turnJsonl"));
            assert!(!caps.iter().any(|v| v == "acp.turnTsv"));
            assert_eq!(
                caps.iter().any(|v| v == "acp.turnDocumentSeries"),
                supported
            );
            assert!(
                !caps
                    .iter()
                    .any(|v| v.contains("Workspace") || v.contains("Snapshot"))
            );
        }
    }

    #[test]
    fn r431_macos_workspace_needs_a_fresh_explicit_pin_without_resume_or_launch_options() {
        let mut data = pin();
        let mut bindings = std::collections::BTreeSet::new();
        for mode in [MAC_WORKSPACE, MAC_TEXT, WINDOWS_WORKSPACE, WINDOWS_TEXT] {
            data["isolation"] = json!(mode);
            let peer = Pin::parse(&data.to_string()).unwrap();
            assert!(bindings.insert(peer.binding()));
            assert_eq!(peer.mac_workspace(), mode == MAC_WORKSPACE);
            assert_eq!(
                peer.workspace_snapshot(),
                matches!(mode, MAC_WORKSPACE | WINDOWS_WORKSPACE)
            );
            assert_eq!(peer.mac_text(), matches!(mode, MAC_WORKSPACE | MAC_TEXT));
            assert_eq!(peer.preview()["isolation"], mode);
            assert!(
                peer.check_options("acp-v2", &["--flag".to_owned()])
                    .is_err()
            );
            assert!(peer.check_options("acp-v2:alternate", &[]).is_err());
            let mut resume = data.clone();
            resume["activeResume"] = json!(true);
            resume["backgroundResume"] = json!(true);
            assert!(Pin::parse(&resume.to_string()).is_err());
        }
        data["isolation"] = json!("macos-wasi-workspace-v2");
        assert!(Pin::parse(&data.to_string()).is_err());
    }

    #[test]
    fn r316_resident_recovery_requires_explicit_new_consent_and_the_same_pinned_pair() {
        let mut data = pin();
        data["residentResume"] = json!(true);
        assert!(Pin::parse(&data.to_string()).is_err());
        data["activeResume"] = json!(true);
        let peer = Pin::parse(&data.to_string()).unwrap();
        assert_eq!(peer.resident_resume(), cfg!(target_os = "linux"));
        assert_eq!(
            peer.preview()["residentResume"] == true,
            cfg!(target_os = "linux")
        );
        let mut old = data.clone();
        old.as_object_mut().unwrap().remove("residentResume");
        let prior = Pin::parse(&old.to_string()).unwrap();
        assert_ne!(prior.binding(), peer.binding());
        assert!(!prior.resident_resume());
        for wrong in [json!(false), json!(1), json!("true")] {
            data["residentResume"] = wrong;
            assert!(Pin::parse(&data.to_string()).is_err());
        }
        for offline in [WINDOWS_TEXT, MAC_TEXT, WINDOWS_WORKSPACE, MAC_WORKSPACE] {
            data["residentResume"] = json!(true);
            data["isolation"] = json!(offline);
            assert!(Pin::parse(&data.to_string()).is_err());
        }
    }

    #[test]
    fn r117_managed_acp_v2_requires_one_pinned_program_and_a_matching_handshake() {
        for (key, bad) in [
            ("workerSha256", json!("X".repeat(64))),
            ("workerSha256", json!("b".repeat(64))),
            ("cliSha256", json!("c".repeat(63))),
            ("name", json!("a\nname")),
            ("version", json!("")),
            ("path", json!("/usr/bin/other")),
            ("args", json!(["--stdio"])),
        ] {
            let mut v = pin();
            v[key] = bad;
            assert!(Pin::parse(&v.to_string()).is_err(), "{key}");
        }
        let expected = Pin::parse(&pin().to_string()).unwrap();
        let mut with_recovery = pin();
        with_recovery["activeResume"] = json!(true);
        let pinned = Pin::parse(&with_recovery.to_string()).unwrap();
        assert_ne!(expected.binding(), pinned.binding());
        assert_eq!(pinned.active_resume(), cfg!(target_os = "linux"));
        for mode in [WINDOWS_TEXT, MAC_TEXT, WINDOWS_WORKSPACE, MAC_WORKSPACE] {
            let mut private = with_recovery.clone();
            private["isolation"] = json!(mode);
            assert!(Pin::parse(&private.to_string()).is_err());
        }
        for bad in [json!(false), json!("true"), json!(1)] {
            with_recovery["activeResume"] = bad;
            assert!(Pin::parse(&with_recovery.to_string()).is_err());
        }
        let handshake = json!({"protocolVersion":2,"info":{"name":expected.name,"version":expected.version},"capabilities":{"session":{}}});
        expected.verify_info(&handshake).unwrap();
        for (key, bad) in [
            ("/protocolVersion", json!(1)),
            ("/info/name", json!("other")),
            ("/info/version", json!("1.0.2")),
            ("/capabilities/session", Value::Null),
        ] {
            let mut v = handshake.clone();
            *v.pointer_mut(key).unwrap() = bad;
            assert!(expected.verify_info(&v).is_err(), "{key}");
        }
        #[cfg(target_os = "linux")]
        {
            for (key, other) in [
                ("name", "different".to_owned()),
                ("version", "2.2.2".into()),
                ("workerSha256", "c".repeat(64)),
                ("cliSha256", "d".repeat(64)),
            ] {
                let mut v = pin();
                v[key] = json!(other);
                assert_ne!(
                    expected.binding(),
                    Pin::parse(&v.to_string()).unwrap().binding()
                );
            }
        }
    }

    #[test]
    fn r182_text_mode_is_explicit_bound_to_the_pair_and_cannot_enable_any_tool() {
        let baseline = Pin::parse(&pin().to_string()).unwrap();
        let mut raw = pin();
        raw["isolation"] = json!(WINDOWS_TEXT);
        let text = Pin::parse(&raw.to_string()).unwrap();
        assert!(text.text_only());
        assert_ne!(baseline.binding(), text.binding());
        assert_eq!(baseline.preview().as_object().unwrap().len(), 3);
        let preview = text.preview();
        assert_eq!(preview.as_object().unwrap().len(), 4);
        assert_eq!(preview["isolation"], WINDOWS_TEXT);
        assert!(!preview.to_string().contains("workerSha256"));
        assert!(text.check_options("acp-v2", &[]).is_ok());
        assert!(text.check_options("acp-v2:other", &[]).is_err());
        for permission in ["worktree:write", "delegate.task", "fs.stat", "redis.get"] {
            assert!(text.check_options("acp-v2", &[permission.into()]).is_err());
        }
        for (key, bad) in [
            ("cliSha256", json!("0".repeat(64))),
            ("workerSha256", json!("0".repeat(64))),
            ("isolation", json!("windows")),
            ("isolation", json!(true)),
            ("network", json!("allow")),
        ] {
            let mut invalid = raw.clone();
            invalid[key] = bad;
            assert!(Pin::parse(&invalid.to_string()).is_err());
        }
    }

    #[test]
    fn r117_every_planned_acp_step_must_match_the_original_peer_before_approval() {
        use crate::orchestration::{
            contract::{CreateRunParams, CreateTaskParams},
            store::OrchestrationStore,
        };
        let mut store = OrchestrationStore::open_in_memory("g").unwrap();
        let peer = Pin::parse(&pin().to_string()).unwrap();
        let (run, _) = store
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "test".into(),
                    lead_agent: "acp-v2".into(),
                    policy_ref: None,
                },
                100,
            )
            .unwrap();
        assert!(peer.verify_plan(&store, &run, "acp-v2").is_err());
        for n in 0..2 {
            store
                .create_task(
                    &CreateTaskParams {
                        run_id: run.clone(),
                        title: format!("task-{n}"),
                        agent_id: "acp-v2".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({"acpPeerRef":peer.binding(),"planOnly":true}),
                        requested_scope: vec!["worktree:read".into()],
                        branch: None,
                    },
                    101,
                )
                .unwrap();
        }
        peer.verify_plan(&store, &run, "acp-v2").unwrap();
        let mut replacement = peer.clone();
        replacement.version.push_str(".2");
        assert!(replacement.verify_plan(&store, &run, "acp-v2").is_err());
        store.conn.execute("UPDATE tasks SET spec_json=json_remove(spec_json,'$.acpPeerRef') WHERE title='task-0'",[]).unwrap();
        assert!(peer.verify_plan(&store, &run, "acp-v2").is_err());
        assert!(requested(" ACP-V2:local "));
        assert!(!requested("acp-v2-preview"));
    }
}

#[cfg(all(target_os = "linux", test))]
#[path = "acp_peer_hosted.rs"]
mod hosted;

#[cfg(test)]
#[path = "acp_background_pin_tests.rs"]
mod background_tests;
