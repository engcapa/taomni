//! Separately signed. No application, CLI or renderer handlers are linked.
#[cfg(target_os = "macos")]
embed_plist::embed_info_plist!("../Info.plist");

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    taomni_agent_isolation::macos::child()
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(5)
}
