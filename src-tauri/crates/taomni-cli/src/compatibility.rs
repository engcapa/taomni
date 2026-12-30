//! Public build information only. This command must run before lease input,
//! discovery or replay handling. It never authenticates a transport peer.

use super::{PROTOCOL_V1, cli_pairing, emit_json_and_exit};
use serde::Serialize;
use serde_json::json;
use std::io::{self, Write};
use std::process::ExitCode;

// The field order is also the order of the one-line desktop comparison.
// Serialize the struct directly so serde_json map feature flags cannot change it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Compatibility {
    ok: bool,
    protocol: &'static str,
    cli_pairing: String,
    os: &'static str,
    architecture: &'static str,
    agent_llm: bool,
}

fn report(args: &[String]) -> Option<Compatibility> {
    if args != ["--json"] {
        return None;
    }
    Some(Compatibility {
        ok: true,
        protocol: PROTOCOL_V1,
        cli_pairing: cli_pairing(),
        os: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
        agent_llm: cfg!(all(target_os = "linux", feature = "agent-llm")),
    })
}

fn write_report(mut output: impl Write, data: &Compatibility) -> io::Result<()> {
    serde_json::to_writer(&mut output, data)?;
    output.write_all(b"\n")?;
    output.flush()
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let Some(data) = report(args) else {
        return emit_json_and_exit(
            &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.usage"}}),
            2,
        );
    };
    if write_report(io::stdout().lock(), &data).is_err() {
        return ExitCode::from(5);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn r1161_offline_build_report_matches_exact_wire_bytes_and_native_features() {
        let wire = include_str!("../../../../contracts/orchestration.v1.schema.json");
        let normalized = wire.replace("\r\n", "\n");
        let schema: serde_json::Value = serde_json::from_str(&normalized).unwrap();
        let digest = hex::encode(Sha256::digest(normalized.as_bytes()));
        let mut bytes = Vec::new();
        write_report(&mut bytes, &report(&["--json".into()]).unwrap()).unwrap();
        let expected = format!(
            concat!(
                r#"{{"ok":true,"protocol":{},"cliPairing":"pair:{}:{}","#,
                r#""os":"{}","architecture":"{}","agentLlm":{}}}"#,
                "\n"
            ),
            schema["protocol"],
            env!("CARGO_PKG_VERSION"),
            digest,
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(all(target_os = "linux", feature = "agent-llm"))
        );
        assert_eq!(bytes, expected.as_bytes());
        assert!(bytes.len() < 512);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["cliPairing"], cli_pairing());
        assert_eq!(value.as_object().unwrap().len(), 6);
    }

    #[test]
    fn r1161_offline_build_report_refuses_profile_lease_and_extra_arguments() {
        assert!(report(&[]).is_none());
        for flag in [
            "--json",
            "--profile-dir",
            "--lease-stdin",
            "--lease-token",
            "--full",
            "--request-id",
            "--query",
            "status",
            "--json ",
            "--help",
            "",
        ] {
            if flag != "--json" {
                assert!(report(&[flag.into()]).is_none());
            }
            for args in [[flag, "--json"], ["--json", flag]] {
                assert!(report(&args.map(String::from)).is_none());
            }
        }
        assert!(report(&["--json".into(), "--profile-dir".into(), "private".into()]).is_none());
    }

    #[test]
    fn r1161_offline_build_report_does_not_succeed_on_truncated_output() {
        let mut short = [0u8; 32];
        let data = report(&["--json".into()]).unwrap();
        assert!(write_report(&mut short[..], &data).is_err());
    }
}
