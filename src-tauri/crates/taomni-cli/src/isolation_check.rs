//! Fixed local diagnostic. No registered profile, credentials, application
//! transport, authentication or caller-selected executable is needed.
use super::{emit_json_and_exit, json};
use std::process::ExitCode;

fn valid(args: &[String]) -> bool {
    args == ["--json"]
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if !valid(args) {
        return emit_json_and_exit(&json!({"ok":false,"error":{"code":"INVALID_INPUT"}}), 2);
    }
    #[cfg(target_os = "macos")]
    {
        use taomni_agent_isolation::macos;
        let observed = macos::check(|| true);
        let ok = observed.complete();
        return emit_json_and_exit(
            &json!({
                "ok":ok,"kind":macos::EVIDENCE,"helperOnly":true,"processGroup":observed.job,
                "sandbox":observed.restricted_token,"allowedRead":observed.allowed_read,
                "deniedRead":observed.denied_read,"deniedWrite":observed.denied_write,
                "deniedLoopback":observed.denied_loopback,"cleaned":observed.cleaned
            }),
            if ok { 0 } else { 5 },
        );
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    return emit_json_and_exit(
        &json!({"ok":false,"error":{"code":"NATIVE_HELPER_UNAVAILABLE"}}),
        5,
    );
    #[cfg(windows)]
    {
        use taomni_agent_isolation::{self as probe, Evidence};
        let observed = std::env::current_exe()
            .ok()
            .map(|path| probe::check(&path, env!("CARGO_PKG_VERSION"), || true))
            .unwrap_or_else(Evidence::unverified);
        let ok = observed.complete();
        emit_json_and_exit(
            &json!({
                "ok":ok,"kind":probe::EVIDENCE,"helperOnly":true,"job":observed.job,
                "restrictedToken":observed.restricted_token,"allowedRead":observed.allowed_read,
                "deniedRead":observed.denied_read,"deniedWrite":observed.denied_write,
                "deniedLoopback":observed.denied_loopback,"cleaned":observed.cleaned
            }),
            if ok { 0 } else { 5 },
        )
    }
}

#[test]
fn r106_isolation_check_never_accepts_a_destination_or_program() {
    assert!(valid(&["--json".into()]));
    for args in [
        "",
        "--json --json",
        "--json --target local",
        "--lease-stdin --json",
        "--program tool --json",
        "--profile-dir unused --json",
    ] {
        let args = args
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert!(!valid(&args));
    }
}
