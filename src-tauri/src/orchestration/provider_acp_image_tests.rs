//! Actual managed command construction in a fresh test process with a
//! disposable profile. Never call spawn, bwrap, provider or real credentials.
use super::*;

#[test]
fn r2935_managed_acp_command_pins_cli_tool_path_and_refuses_lost_original_before_spawn() {
    use sha2::{Digest, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt};
    const CHILD: &str = "TAOMNI_TEST_SEALED_ACP_COMMAND";
    if let Some(cli) = std::env::var_os(CHILD) {
        let cli = std::path::PathBuf::from(cli);
        let program = std::env::var("TAOMNI_ORCH_ACP_BIN").unwrap();
        let mut f = ManagedLaunchFixture::new();
        for (key, value) in &mut f.env {
            if key == "TAOMNI_PROVIDER_INSTANCE" {
                *value = "acp".into();
            }
        }
        f.env.extend([
            ("TAOMNI_AGENT_ID".into(), "acp-v2".into()),
            ("TAOMNI_CLI_BIN".into(), cli.to_str().unwrap().into()),
            ("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()),
        ]);
        let pin = crate::orchestration::acp_peer::Pin::configured().unwrap();
        let prepared = command(&program, &f.cwd, &f.env).unwrap();
        assert!(prepared.acp_matches(Some(&pin)));
        assert!(!prepared.acp_matches(None));
        assert!(prepared.check_acp_sources().is_ok());
        let cmd = prepared.as_std();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args.iter().filter(|&&s| s == "--ro-bind-data").count(), 2);
        assert!(!args.contains(&program.as_str()));
        assert!(
            !args
                .windows(3)
                .any(|a| a[0] == "--ro-bind" && a[1] == cli.to_str().unwrap())
        );
        assert!(args.windows(3).any(|a| a[0]=="--ro-bind" && a[1]==f.lease.parent().unwrap().to_str().unwrap()));
        assert!(
            args.windows(3)
                .any(|a| a[0] == "--ro-bind" && a[1] == f.cwd.to_str().unwrap() && a[2] == a[1])
        );
        assert!(!args.contains(&"--share-net"));
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "TAOMNI_CLI_BIN" && value == Some(cli.as_os_str()))
        );
        let old = cli.with_extension("old");
        fs::rename(&cli, &old).unwrap();
        fs::copy(&old, &cli).unwrap();
        assert!(!prepared.acp_matches(Some(&pin)));
        assert!(prepared.check_acp_sources().is_err());
        // Low-level bare command cannot shed this retained guard.
        assert!(prepared.into_command().is_err());
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cli = root.join("cli");
    let program = root.join("worker");
    let sample = |path: &Path, bytes: &[u8]| {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        hex::encode(Sha256::digest(bytes))
    };
    let pin = serde_json::json!({"name":"fixture","version":"v2",
        "workerSha256":sample(&program,b"worker"),
        "cliSha256":sample(&cli,b"cli")})
    .to_string();
    let (_, module) = module_path!().split_once("::").unwrap();
    let test = format!(
        "{module}::r2935_managed_acp_command_pins_cli_tool_path_and_refuses_lost_original_before_spawn"
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test, "--test-threads=1"])
        .arg("--nocapture")
        .env(CHILD, &cli)
        .env("TAOMNI_ORCH_ACP_BIN", &program)
        .env("TAOMNI_ORCH_ACP_V2_PIN", pin)
        .env_remove("TAOMNI_ORCH_PROVIDER_NETWORK")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}
