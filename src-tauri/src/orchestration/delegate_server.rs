//! Stdio launch data is derived solely from the managed dispatch. The provider
//! receives a path to the narrow delegate lease, never a raw credential.
use serde_json::{Value, json};
use std::path::Path;

pub(super) struct Server {
    command: String,
    status: bool,
    env: Vec<(String, String)>,
}

impl Server {
    pub(super) fn for_launch(
        managed: bool,
        role: &str,
        scope: &str,
        env: &[(String, String)],
    ) -> Option<Self> {
        let mut names = std::collections::HashSet::new();
        if env.iter().any(|(name, _)| !names.insert(name)) {
            return None;
        }
        let get = |name: &str| {
            env.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
        };
        if !super::delegate_authority::enabled(managed, role, get("TAOMNI_AGENT_ID")?, scope) {
            return None;
        }
        let command = get("TAOMNI_CLI_BIN")?;
        if !Path::new(command).is_absolute() {
            return None;
        }
        let dispatch = get("TAOMNI_DISPATCH_ID")?;
        let lease = Path::new(get("TAOMNI_LEASE_FILE")?);
        if !super::provider_private::valid_dispatch_id(dispatch)
            || !lease.is_absolute()
            || !lease.ends_with(
                Path::new(".leases")
                    .join(dispatch)
                    .join(format!("{dispatch}.lease")),
            )
        {
            return None;
        }
        let keys = [
            "TAOMNI_AGENT_ID",
            "TAOMNI_PROFILE_DIR",
            "TAOMNI_DISPATCH_ID",
            "TAOMNI_RUN_ID",
            "TAOMNI_TASK_ID",
        ];
        let mut vars = keys
            .iter()
            .map(|k| Some((k.to_string(), get(k)?.to_owned())))
            .collect::<Option<Vec<_>>>()?;
        vars.push((
            "TAOMNI_LEASE_FILE".into(),
            lease.with_extension("delegate.lease").to_str()?.to_owned(),
        ));
        let status = serde_json::from_str::<Vec<String>>(scope)
            .is_ok_and(|v| super::delegate_plan::status_scope(&v));
        if status {
            vars.push(("TAOMNI_DELEGATE_STATUS".into(), "1".into()));
        }
        Some(Self {
            status,
            command: command.into(),
            env: vars,
        })
    }

    pub(super) fn claude_config(&self) -> String {
        let env: std::collections::BTreeMap<_, _> = self.env.iter().cloned().collect();
        json!({"mcpServers":{"taomni":{"type":"stdio","command":self.command,
            "args":["orchestration","delegate-mcp"],"env":env}}})
        .to_string()
    }

    pub(super) fn codex_config(&self) -> Value {
        let env: std::collections::BTreeMap<_, _> = self.env.iter().cloned().collect();
        let tools = if self.status {
            json!(["delegate_task", "delegate_status"])
        } else {
            json!(["delegate_task"])
        };
        json!({"mcp_servers":{"taomni":{
            "command":self.command, "args":["orchestration","delegate-mcp"],
            "env":env, "required":true,"enabled_tools":tools,
        }}})
    }

    pub(super) fn acp_config(&self) -> Value {
        let vars = self
            .env
            .iter()
            .map(|(k, v)| json!({"name":k,"value":v}))
            .collect::<Vec<_>>();
        json!({"name":"taomni","command":self.command,"args":["orchestration","delegate-mcp"],"env":vars})
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn r59_only_managed_coordinators_with_both_actions_get_the_internal_server() {
    let mut env: Vec<_> = [
        ("TAOMNI_AGENT_ID", "Claude Code"),
        ("TAOMNI_CLI_BIN", "/app/cli"),
        ("TAOMNI_PROFILE_DIR", "/profile"),
        ("TAOMNI_LEASE_FILE", "/profile/.leases/d/d.lease"),
        ("TAOMNI_DISPATCH_ID", "d"),
        ("TAOMNI_RUN_ID", "r"),
        ("TAOMNI_TASK_ID", "t"),
        ("SECRET", "do-not-propagate"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let scope = r#"["worktree:read","delegate.task"]"#;
    for (managed, role, actions) in [
        (false, "coordinator", scope),
        (true, "worker", scope),
        (true, "coordinator", r#"["delegate.task"]"#),
        (true, "coordinator", r#"["worktree:read"]"#),
    ] {
        assert!(Server::for_launch(managed, role, actions, &env).is_none());
    }
    for agent in ["Claude Code", "ACP · Gemini", "Codex", "acp-v2"] {
        env[0].1 = agent.into();
        let server = Server::for_launch(true, "coordinator", scope, &env).unwrap();
        for config in [
            server.claude_config(),
            server.acp_config().to_string(),
            server.codex_config().to_string(),
        ] {
            assert!(config.contains("delegate-mcp") && config.contains("/app/cli"));
            assert!(!config.contains("do-not-propagate"));
            assert!(config.contains("/d/d.delegate.lease"));
            assert!(!config.contains("/d/d.lease"));
        }
    }
    let extra = env[1].clone();
    env.push(extra);
    assert!(Server::for_launch(true, "coordinator", scope, &env).is_none());
    env.pop();
    env[0].1 = "acp-v2-preview".into();
    assert!(Server::for_launch(true, "coordinator", scope, &env).is_none());
    env[0].1 = "Codex".into();
    assert!(
        Server::for_launch(
            true,
            "coordinator",
            r#"["delegate.task","worktree:read","model.request"]"#,
            &env
        )
        .is_none()
    );
    let codex = Server::for_launch(true, "coordinator", scope, &env)
        .unwrap()
        .codex_config();
    assert_eq!(
        codex["mcp_servers"]["taomni"]["enabled_tools"],
        json!(["delegate_task"])
    );
    assert_eq!(codex["mcp_servers"]["taomni"]["required"], true);
    env[1].1 = "relative".into();
    assert!(Server::for_launch(true, "coordinator", scope, &env).is_none());
}

#[cfg(all(test, target_os = "linux"))]
#[path = "delegate_native.rs"]
mod native;
