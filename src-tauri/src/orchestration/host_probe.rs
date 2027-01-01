//! An active probe belongs to the requesting main desktop. It never holds
//! the SQLite writer across a child process and never authorizes a provider.
use super::{
    admission,
    contract::{
        AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
        OrchestrationResponse,
    },
    domain_auth,
    service::OrchestrationService,
};
use serde_json::{Value, json};
use std::sync::Mutex;

const PURPOSE: &str = "platform.probe.active";
static IN_FLIGHT: Mutex<()> = Mutex::new(());

fn rejected() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sandboxUnverified",
    )
}

pub(super) fn eligible(principal: &AuthenticatedPrincipal) -> bool {
    domain_auth::is_desktop_human(principal)
        && principal.channel == "desktop:main"
        && principal.audience == "taomni.orchestration.desktop"
        && principal.device_id.as_deref() == Some("local-desktop")
}

pub(super) fn execute(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: OrchestrationRequest,
    epoch: u64,
) -> OrchestrationResponse {
    match checked(service, principal, &req, epoch, measure) {
        Ok((seq, result)) => OrchestrationResponse::success(req.request_id, seq, result, None),
        Err(e) => OrchestrationResponse::failure(req.request_id, e, None),
    }
}

fn checked(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
    probe: impl FnOnce(&dyn Fn() -> bool) -> Value,
) -> Result<(u64, Value), OrchestrationError> {
    if !eligible(principal)
        || req.command != "platform.probe"
        || req.params.as_object().is_none_or(|obj| !obj.is_empty())
        || !service.is_primary_writer()
    {
        return Err(rejected());
    }
    let _slot = IN_FLIGHT.try_lock().map_err(|_| rejected())?;
    let snapshot = || {
        let store = service.store_guard()?;
        admission::authorize(&store, principal, req)?;
        let _guard = service.authority_guard(PURPOSE, epoch)?;
        store.watermark_seq().map_err(|_| rejected())
    };
    snapshot()?;
    let live = || {
        service.is_primary_writer() && !service.is_vault_locked() && service.vault_epoch() == epoch
    };
    let result = probe(&live);
    Ok((snapshot()?, result))
}

#[cfg(target_os = "linux")]
fn measure(live: &dyn Fn() -> bool) -> Value {
    let (probe, mounts) = super::controlled_exec::measure_linux(live);
    match mounts {
        Some(mounts) => json!({"probe":probe, "mounts":mounts}),
        None => json!({"probe":probe}),
    }
}

#[cfg(target_os = "macos")]
fn measure(live: &dyn Fn() -> bool) -> Value {
    use taomni_agent_isolation::macos;
    let mut probe = super::policy::PlatformIsolationProbe::probe_current_host();
    let observed = macos::check(live);
    probe.evidence_version = macos::EVIDENCE.into();
    json!({"probe":probe,"helper":{
        "kind":macos::EVIDENCE,"processGroup":observed.job,"sandbox":observed.restricted_token,
        "allowedRead":observed.allowed_read,"deniedRead":observed.denied_read,
        "deniedWrite":observed.denied_write,"deniedLoopback":observed.denied_loopback,
        "cleaned":observed.cleaned,"complete":observed.complete()
    }})
}

#[cfg(windows)]
fn measure(live: &dyn Fn() -> bool) -> Value {
    use taomni_agent_isolation::{self as sandbox, Evidence};
    let mut probe = super::policy::PlatformIsolationProbe::probe_current_host();
    let cli = std::env::current_exe()
        .ok()
        .and_then(|exe| super::cli_install::resolve_managed_cli_binary(&exe).ok());
    let measured = cli
        .map(|cli| sandbox::check(&cli.path, env!("CARGO_PKG_VERSION"), live))
        .unwrap_or_else(Evidence::unverified);
    // The checks apply only to this copy of the fixed helper. Do not
    // upgrade the general provider flags even if all checks succeeded.
    probe.evidence_version = sandbox::EVIDENCE.into();
    json!({"probe":probe,"helper":{
        "kind":sandbox::EVIDENCE, "job":measured.job,"restrictedToken":measured.restricted_token,
        "allowedRead":measured.allowed_read,"deniedRead":measured.denied_read,"deniedWrite":measured.denied_write,
        "deniedLoopback":measured.denied_loopback,"cleaned":measured.cleaned,"complete":measured.complete()
    }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{contract::ORCHESTRATION_PROTOCOL_V1, store::now_ms};

    #[test]
    fn r106_probe_releases_the_writer_and_cannot_survive_relock() {
        let dir = tempfile::tempdir().unwrap();
        let service = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
        let now = now_ms();
        let main = AuthenticatedPrincipal::desktop_human("main", now);
        let detached = AuthenticatedPrincipal::desktop_human("other", now);
        let epoch = service.vault_epoch();
        let mut req = OrchestrationRequest {
            command: "platform.probe".into(),
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            params: json!({"program":"invalid"}),
            request_id: "check".into(),
        };
        assert!(checked(&service, &main, &req, epoch, |_| panic!("input accepted")).is_err());
        req.params = json!({});
        assert!(
            checked(&service, &detached, &req, epoch, |_| panic!(
                "detached launch"
            ))
            .is_err()
        );
        let mut ran = false;
        let res = checked(&service, &main, &req, epoch, |live| {
            ran = true;
            assert!(live());
            service.commit(|_| Ok(())).unwrap();
            assert!(checked(&service, &main, &req, epoch, |_| panic!("concurrent check")).is_err());
            service.on_vault_locked(now).unwrap();
            service.on_vault_unlocked();
            assert!(!live());
            json!({"probe":{"platform":"old"}})
        });
        assert!(ran);
        assert!(res.is_err());
        assert!(checked(&service, &main, &req, epoch, |_| panic!("stale launch")).is_err());
        let (_, response) = checked(
            &service,
            &main,
            &req,
            service.vault_epoch(),
            |_| json!({"fresh":true}),
        )
        .unwrap();
        assert_eq!(response, json!({"fresh":true}));
    }
}
