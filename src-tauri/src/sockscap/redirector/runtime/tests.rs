use super::bridge::read_bridge_event;
use super::bridge_stop::{BridgeCleanup, BridgeTerminal, terminal_event};
use super::capture_loop::{capture_result, relay_flow_capacity};
use super::flow::process_path;
use super::recovery::connectivity_probe_warning;
use super::recovery::parse_recovery_probe_targets;
use super::udp::should_block_udp;
use crate::sockscap::redirector::bridge_protocol::{BridgeEvent, ManagementReader, encode_line};
use crate::sockscap::redirector::ipc::TunnelInfo;
use crate::sockscap::relay::MAX_ACTIVE_RELAY_FLOWS;
use std::net::SocketAddr;
use tokio::io::{AsyncWriteExt, BufReader, duplex};

#[test]
fn udp_443_is_blocked_only_for_in_scope_flows_when_enabled() {
    let quic: SocketAddr = "1.1.1.1:443".parse().unwrap();
    let dns: SocketAddr = "1.1.1.1:53".parse().unwrap();
    assert!(should_block_udp(true, true, quic));
    assert!(!should_block_udp(false, true, quic));
    assert!(!should_block_udp(true, false, quic));
    assert!(!should_block_udp(true, true, dns));
}

#[test]
fn process_path_ignores_empty_metadata() {
    let empty = TunnelInfo {
        pid: Some(1),
        process_name: Some("  ".into()),
    };
    assert_eq!(process_path(Some(&empty)), None);
}

#[test]
fn recovery_probe_targets_require_numeric_socket_addresses() {
    let targets = parse_recovery_probe_targets("127.0.0.1:80,[::1]:443").unwrap();
    assert_eq!(targets.len(), 2);
    assert!(parse_recovery_probe_targets("example.com:443").is_err());
    assert!(parse_recovery_probe_targets("  ").is_err());
}

#[test]
fn failed_connectivity_probe_is_advisory_after_inert_recovery() {
    let warning = connectivity_probe_warning(Err("host is offline".into()));
    assert_eq!(warning.as_deref(), Some("host is offline"));
    assert!(connectivity_probe_warning(Ok(())).is_none());
}

#[test]
fn relay_capacity_reserves_descriptors_for_the_desktop_app() {
    assert_eq!(relay_flow_capacity(256), 64);
    assert_eq!(relay_flow_capacity(1_024), 448);
    assert_eq!(relay_flow_capacity(4_096), MAX_ACTIVE_RELAY_FLOWS);
    assert_eq!(relay_flow_capacity(u64::MAX), MAX_ACTIVE_RELAY_FLOWS);
}

#[tokio::test]
async fn partial_bridge_event_survives_cancelled_read_then_eof_is_reported() {
    let event = BridgeEvent::Pong {
        version: 1,
        request_id: 4,
        session_id: "session".into(),
        generation: 2,
    };
    let bytes = encode_line(&event).unwrap().into_bytes();
    let (mut writer, reader) = duplex(4096);
    let mut reader = ManagementReader::new(BufReader::with_capacity(9, reader));
    writer.write_all(&bytes[..20]).await.unwrap();
    tokio::select! {
        biased;
        result = read_bridge_event(&mut reader) => panic!("partial event completed: {result:?}"),
        _ = std::future::ready(()) => {},
    }
    writer.write_all(&bytes[20..]).await.unwrap();
    assert_eq!(read_bridge_event(&mut reader).await.unwrap(), event);
    writer.shutdown().await.unwrap();
    assert_eq!(
        read_bridge_event(&mut reader).await.unwrap_err(),
        "Redirector bridge event channel closed"
    );
}

#[test]
fn only_matching_terminal_inert_events_complete_stop() {
    let new_unsolicited_stop = BridgeEvent::Stopped {
        version: 1,
        request_id: 0,
        session_id: "session".into(),
        generation: 2,
        reason: Some("SocksCap module host pid 12 exited".into()),
    };
    assert!(
        matches!(terminal_event(&new_unsolicited_stop, "session", 2, None),
        Some(BridgeTerminal::Inert { reason: Some(reason) }) if reason == "SocksCap module host pid 12 exited")
    );
    assert!(terminal_event(&new_unsolicited_stop, "other", 2, None).is_none());
    assert!(terminal_event(&new_unsolicited_stop, "session", 3, None).is_none());

    let normal_stop = BridgeEvent::Stopped {
        version: 1,
        request_id: 9,
        session_id: "session".into(),
        generation: 2,
        reason: None,
    };
    assert!(terminal_event(&normal_stop, "session", 2, None).is_none());
    assert!(terminal_event(&normal_stop, "session", 2, Some(8)).is_none());
    assert!(matches!(
        terminal_event(&normal_stop, "session", 2, Some(9)),
        Some(BridgeTerminal::Inert { reason: None })
    ));
    let legacy_unsolicited_stop = BridgeEvent::Stopped {
        version: 1,
        request_id: 0,
        session_id: "session".into(),
        generation: 2,
        reason: None,
    };
    assert!(
        matches!(terminal_event(&legacy_unsolicited_stop, "session", 2, None), Some(BridgeTerminal::Inert { reason: Some(reason) }) if reason.contains("unexpectedly"))
    );
}

#[test]
fn terminal_cleanup_failure_does_not_replace_original_cause() {
    let event = BridgeEvent::Error {
        version: 1,
        request_id: None,
        message: "Redirector Provider closed the control channel".into(),
        cleanup_error: Some("disable Redirector interception: Broken pipe".into()),
    };
    assert!(
        matches!(terminal_event(&event, "session", 2, None), Some(BridgeTerminal::Failed { reason, cleanup_error }) if reason == "Redirector Provider closed the control channel" && cleanup_error.contains("Broken pipe"))
    );
    let result = capture_result(
        Some("Redirector bridge event channel failed"),
        &BridgeCleanup {
            cleanup_error: Some("Redirector bridge event channel closed".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        result.unwrap_err(),
        "Redirector bridge event channel failed; cleanup also failed: Redirector bridge event channel closed"
    );
    assert!(
        capture_result(
            None,
            &BridgeCleanup {
                inert_cleanup_confirmed: true,
                ..Default::default()
            }
        )
        .is_ok()
    );
}
