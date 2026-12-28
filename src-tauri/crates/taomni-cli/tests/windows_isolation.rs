#![cfg(windows)]
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::Path,
    process::{Command, Stdio},
};

fn scratch() -> BTreeSet<OsString> {
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .map(|v| v.unwrap().file_name())
        .filter(|v| v.to_string_lossy().starts_with("taomni-agent-"))
        .collect()
}

#[test]
#[ignore = "hosted x64 Windows AppContainer and per-process Job enforcement"]
fn windows_isolation_check_denies_unrestricted_invocation_and_releases_temporary_resources() {
    let exe = Path::new(env!("CARGO_BIN_EXE_taomni-cli"));
    let before = scratch();
    let launch = |args: &[&str]| {
        Command::new(exe)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let normal = launch(&[
        taomni_agent_isolation::CHILD,
        "1",
        env!("CARGO_PKG_VERSION"),
    ]);
    assert_eq!(normal.status.code(), Some(1));
    assert!(normal.stdout.is_empty());
    assert!(normal.stderr.is_empty());
    let wrong = launch(&[
        "orchestration",
        "isolation-check",
        "--program",
        "unused",
        "--json",
    ]);
    assert_eq!(wrong.status.code(), Some(2));
    let failed = taomni_agent_isolation::check(exe, "different-build", || true);
    assert!(!failed.complete());
    let calls = std::cell::Cell::new(0);
    let cancelled = taomni_agent_isolation::check(exe, env!("CARGO_PKG_VERSION"), || {
        calls.set(calls.get() + 1);
        calls.get() < 3
    });
    assert!(calls.get() >= 3);
    assert!(!cancelled.complete());
    for _ in 0..2 {
        let run = launch(&["orchestration", "isolation-check", "--json"]);
        let reply: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        println!("{}", reply);
        assert!(run.status.success());
        assert!(run.stderr.is_empty());
        assert_eq!(reply["kind"], taomni_agent_isolation::EVIDENCE);
        for flag in [
            "ok",
            "helperOnly",
            "job",
            "restrictedToken",
            "allowedRead",
            "deniedRead",
            "deniedWrite",
            "deniedLoopback",
            "cleaned",
        ] {
            assert_eq!(reply[flag], true, "{flag}");
        }
    }
    assert_eq!(before, scratch());
}
