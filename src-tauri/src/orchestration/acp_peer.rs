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
    worker_sha256: String,
    cli_sha256: String,
}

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
        {
            return Err(unavailable());
        }
        Ok(value)
    }

    pub(super) fn configured() -> Result<Self, OrchestrationError> {
        if !cfg!(target_os = "linux")
            || !std::env::var("TAOMNI_ORCH_ACP_BIN").is_ok_and(|p| Path::new(&p).is_absolute())
        {
            return Err(unavailable());
        }
        Self::parse(&std::env::var("TAOMNI_ORCH_ACP_V2_PIN").map_err(|_| unavailable())?)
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
        if provider != "acp"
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
