//! Private dispatch entry point. Check the actual read-only mount in the
//! worker namespace, then replace this process with the exact pinned peer.
use super::model_bridge::{loopback_only, verified_worker};
use std::{
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode},
};

const PROGRAM: &str = "/run/taomni/provider";

fn valid_arguments(provider: &str, args: &[String]) -> bool {
    if provider == "pty" {
        return args.is_empty();
    }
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

fn private_terminal() -> bool {
    // All streams must be terminals and belong to this private namespace.
    if [0, 1, 2].iter().any(|fd| unsafe { libc::isatty(*fd) } != 1)
        || std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("TAOMNI_"))
        || std::env::current_dir().ok().as_deref() != Some(Path::new("/workspace"))
    {
        return false;
    }
    unsafe {
        let pid = libc::getpid();
        if libc::getsid(0) != pid && libc::setsid() < 0 {
            return false;
        }
        if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 || libc::tcgetpgrp(0) != libc::getpgrp() {
            return false;
        }
        (1..=2).all(|fd| libc::tcgetsid(fd) == pid)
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
    if provider == "pty" && !private_terminal() {
        return denied;
    }
    let _ = Command::new(PROGRAM).args(rest).exec();
    denied
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r119_terminal_mode_never_accepts_executable_options_or_inline_input() {
        assert!(valid_arguments("pty", &[]));
        for input in ["--acp", "--model", "text", "/bin/other", "-c"] {
            assert!(!valid_arguments("pty", &[input.into()]));
        }
    }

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
