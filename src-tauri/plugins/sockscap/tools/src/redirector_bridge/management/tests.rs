use super::*;
use crate::redirector_bridge::{parse_options, process_start_micros};
use std::sync::atomic::{AtomicU64, Ordering};
use taomni_redirector::bridge_protocol::encode_line;
use taomni_redirector::ipc::{InterceptConf, read_optional_frame};
use tokio::io::{AsyncBufReadExt, BufReader, duplex};
use tokio::process::Command;

#[derive(Clone, Copy)]
enum EndMode {
    OwnerExit,
    RequestedStop,
    ProviderExit,
}

#[tokio::test]
async fn module_exit_after_apply_resets_scope_before_sending_stopped() {
    run_management_case(EndMode::OwnerExit).await;
}

#[tokio::test]
async fn requested_stop_waits_for_inert_scope_and_returns_matching_request() {
    run_management_case(EndMode::RequestedStop).await;
}

#[tokio::test]
async fn provider_disconnect_reports_first_failure_and_cleanup_separately() {
    run_management_case(EndMode::ProviderExit).await;
}

async fn run_management_case(mode: EndMode) {
    let mut owner = Command::new("/bin/sleep")
        .arg("30")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = owner.id().unwrap();
    let birth = process_start_micros(pid).unwrap();
    let core = std::process::id();
    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);
    let test = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
    let flow_path = format!("/tmp/taomni-redirector-flow-unit-{core}-{test}.sock");
    let provider_path = format!("/tmp/taomni-redirector-provider-unit-{core}-{test}.sock");
    let listener = UnixListener::bind(&provider_path).unwrap();
    let _cleanup = crate::redirector_bridge::SocketCleanup(provider_path.clone().into());
    let options = parse_options(
        [
            "--parent-pid",
            &core.to_string(),
            "--module-host",
            &format!("{pid}:{birth}"),
            "--provider-socket",
            &provider_path,
            "--flow-socket",
            &flow_path,
            "--redirector",
            "/bin/sleep",
        ]
        .into_iter()
        .map(str::to_owned),
        true,
    )
    .unwrap();
    let (control, mut provider) = UnixStream::pair().unwrap();
    let (command_input, mut commands) = duplex(4096);
    let (event_output, events) = duplex(4096);
    let mut launcher = Command::new("/bin/sleep")
        .arg("30")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut signals = ShutdownSignals::new().unwrap();
    let bridge = manage(
        &options,
        &listener,
        &mut launcher,
        &mut signals,
        (control, core),
        BufReader::new(command_input),
        event_output,
    );
    let observe = async {
        let mut lines = BufReader::new(events).lines();
        let event = |line: String| decode_line::<BridgeEvent>(&line).unwrap();
        assert!(matches!(
            event(lines.next_line().await.unwrap().unwrap()),
            BridgeEvent::ControlReady { .. }
        ));
        let actions = vec!["/Applications/QA Fixture.app/".to_string()];
        let apply = BridgeCommand::Apply {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 1,
            session_id: "qa-scope".into(),
            generation: 1,
            actions: actions.clone(),
        };
        commands
            .write_all(encode_line(&apply).unwrap().as_bytes())
            .await
            .unwrap();
        let applied: InterceptConf = read_optional_frame(&mut provider).await.unwrap().unwrap();
        assert_eq!(applied.actions, actions);
        assert!(matches!(
            event(lines.next_line().await.unwrap().unwrap()),
            BridgeEvent::Applied { request_id: 1, .. }
        ));
        let ping = BridgeCommand::Ping {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 2,
            session_id: "qa-scope".into(),
            generation: 1,
        };
        let ping = encode_line(&ping).unwrap().into_bytes();
        commands.write_all(&ping[..20]).await.unwrap();
        // At least one actual owner/health tick must race with this partial
        // frame. The management loop must not lose the prefix on cancellation.
        tokio::time::sleep(HEARTBEAT_CHECK + Duration::from_millis(100)).await;
        commands.write_all(&ping[20..]).await.unwrap();
        assert!(matches!(
            event(lines.next_line().await.unwrap().unwrap()),
            BridgeEvent::Pong { request_id: 2, .. }
        ));

        match mode {
            EndMode::OwnerExit => owner.kill().await.unwrap(),
            EndMode::RequestedStop => {
                let stop = BridgeCommand::Stop {
                    version: BRIDGE_PROTOCOL_VERSION,
                    request_id: 3,
                    session_id: "qa-scope".into(),
                    generation: 1,
                };
                commands
                    .write_all(encode_line(&stop).unwrap().as_bytes())
                    .await
                    .unwrap();
            }
            EndMode::ProviderExit => {
                drop(provider);
                assert!(
                    matches!(event(lines.next_line().await.unwrap().unwrap()), BridgeEvent::Error { message, cleanup_error: Some(cleanup), .. } if message == "Redirector Provider closed the control channel" && cleanup.contains("disable Redirector interception"))
                );
                return;
            }
        }
        let inert: InterceptConf = read_optional_frame(&mut provider).await.unwrap().unwrap();
        assert_eq!(inert.actions.len(), 1);
        assert!(inert.actions[0].starts_with("/__taomni_no_process__/"));
        let stopped = event(lines.next_line().await.unwrap().unwrap());
        match mode {
            EndMode::OwnerExit => assert!(
                matches!(stopped, BridgeEvent::Stopped { request_id: 0, generation: 1, session_id, reason: Some(reason), .. } if session_id == "qa-scope" && reason == format!("SocksCap module host pid {pid} exited"))
            ),
            EndMode::RequestedStop => assert!(
                matches!(stopped, BridgeEvent::Stopped { request_id: 3, generation: 1, session_id, reason: None, .. } if session_id == "qa-scope")
            ),
            EndMode::ProviderExit => unreachable!(),
        }
        assert!(
            read_optional_frame::<_, InterceptConf>(&mut provider)
                .await
                .unwrap()
                .is_none()
        );
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(7), async {
        tokio::join!(bridge, observe)
    })
    .await
    .unwrap();
    match mode {
        EndMode::ProviderExit => assert!(result.unwrap_err().contains("cleanup also failed")),
        _ => result.unwrap(),
    }
    launcher.kill().await.unwrap();
}

#[test]
fn bridge_flow_admission_reserves_two_descriptors_per_flow_and_backs_off_on_exhaustion() {
    assert_eq!(bridge_flow_capacity(256), 64);
    assert_eq!(bridge_flow_capacity(4096), 512);
    assert_eq!(bridge_flow_capacity(64), 1);
    assert!(retryable_accept_error(&std::io::Error::from_raw_os_error(
        libc::EMFILE
    )));
    assert!(retryable_accept_error(&std::io::Error::from_raw_os_error(
        libc::ENFILE
    )));
    assert!(!retryable_accept_error(&std::io::Error::from_raw_os_error(
        libc::EINVAL
    )));
}
