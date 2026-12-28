//! Private dispatch entry point. Check the actual read-only mount in the
//! worker namespace, then replace this process with the exact ACP peer.
use super::model_bridge::{loopback_only, verified_worker};
use std::{
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode},
};

const PROGRAM: &str = "/run/taomni/provider";

fn valid_arguments(provider: &str, args: &[String]) -> bool {
    if provider != "acp-v2" {
        return false;
    }
    match args {
        [flag] => flag == "--acp",
        [flag, option, model] => {
            flag == "--acp"
                && option == "--model"
                && model.len() <= 128
                && model
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && model.bytes().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'/' | b':')
                })
                && !model.contains("..")
        }
        _ => false,
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let denied = ExitCode::from(5);
    let [provider, digest, rest @ ..] = args else {
        return denied;
    };
    if !valid_arguments(provider, rest)
        || digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || std::env::var("HOME").as_deref() != Ok("/home/worker")
        || !std::fs::read_to_string("/proc/net/dev").is_ok_and(|s| loopback_only(&s))
        || !Path::new(PROGRAM)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= 1024 * 1024 * 1024)
        || !verified_worker(digest)
    {
        return denied;
    }
    let _ = Command::new(PROGRAM).args(rest).exec();
    denied
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r117_only_the_acp_transport_and_an_independent_model_id_are_accepted() {
        assert!(valid_arguments("acp-v2", &["--acp".into()]));
        assert!(valid_arguments(
            "acp-v2",
            &["--acp".into(), "--model".into(), "local/model:1.2".into()]
        ));
        for model in [
            "",
            "--tool",
            "./path",
            "../config",
            "x/v/../key",
            "a\nb",
            "name=value",
            "/usr/bin/tool",
        ] {
            assert!(!valid_arguments(
                "acp-v2",
                &["--acp".into(), "--model".into(), model.into()]
            ));
        }
        assert!(!valid_arguments("acp", &["--acp".into()]));
        assert!(!valid_arguments("acp-v2", &["--other".into()]));
        assert!(!valid_arguments(
            "acp-v2",
            &["--acp".into(), "--model=x".into()]
        ));
    }
}
