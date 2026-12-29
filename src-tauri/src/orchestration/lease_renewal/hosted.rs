//! Hosted-only extension of the managed resident fixture. Keep the actual
//! dispatch and provider alive beyond the production CLI TTL.
use super::*;
use crate::orchestration::cli_test::invoke_cli;
use std::{path::Path, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

pub(in crate::orchestration) async fn verify_managed_renewal(
    supervisor: &Arc<OrchestrationSupervisor>,
    dispatch: &str,
    profile: &Path,
) {
    let cli = std::env::var_os("TAOMNI_QA_CLI").expect("matching CLI");
    let file = supervisor.workers.lock().await[dispatch]
        .lease_file
        .clone()
        .unwrap();
    let original = file.owner.as_ref().unwrap().expires;
    let token = zeroize::Zeroizing::new(std::fs::read_to_string(&file).unwrap());
    let status = || {
        let (code, body, _) = invoke_cli(&cli, Some(profile), &["status"], Some(token.trim()));
        assert_eq!(code, 0, "{body}");
        assert_eq!(body["ok"], true);
    };
    status();
    let stop = CancellationToken::new();
    let sweep = tokio::spawn(supervisor.clone().monitor_leases(stop.clone()));
    let wait = u64::try_from(original - now_ms()).unwrap();
    tokio::time::sleep(Duration::from_millis(wait + 1_000)).await;
    stop.cancel();
    sweep.await.unwrap();
    assert!(now_ms() > original);
    assert!(!supervisor.service.is_frozen());
    status();
    let current = supervisor.workers.lock().await[dispatch]
        .lease_file
        .clone()
        .unwrap();
    assert!(std::fs::read(&current).unwrap() == token.as_bytes());
    let expiry = current.owner.as_ref().unwrap().expires;
    assert!(expiry > original);
    let count:i64=supervisor.service.store_guard().unwrap().conn.query_row(
        "SELECT COUNT(*) FROM events WHERE entity_id=?1 AND event_type='dispatch.lease_extension_authorized'
          AND json_extract(projection_json,'$.previousExpiresAtMs')=?2
          AND json_extract(projection_json,'$.authorizedUntilMs')=?3",
        params![dispatch,original,expiry],|r|r.get(0)
    ).unwrap();
    assert_eq!(count, 1);
}
