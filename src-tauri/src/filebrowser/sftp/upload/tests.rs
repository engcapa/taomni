use super::*;
use bytes::Bytes;
use russh_sftp::client::{Config, SftpSession};
use russh_sftp::protocol::{Handle, Packet, StatusCode, Version};
use tokio::io::DuplexStream;
use tokio::sync::Notify;
use tokio::time::{Duration, timeout};

async fn receive(peer: &mut DuplexStream) -> Packet {
    let mut data = vec![0; peer.read_u32().await.unwrap() as usize];
    peer.read_exact(&mut data).await.unwrap();
    Packet::try_from(&mut Bytes::from(data)).unwrap()
}

async fn send(peer: &mut DuplexStream, packet: Packet) {
    peer.write_all(&Bytes::try_from(packet).unwrap())
        .await
        .unwrap();
}

// Exercise the real request queue with one outstanding WRITE. Delay or
// withhold replies at exact protocol boundaries without an external sshd.
async fn start_upload(
    handle: Arc<TransferHandle>,
    paused: Arc<Notify>,
    size: usize,
    timeout_secs: u64,
) -> (DuplexStream, tokio::task::JoinHandle<Result<(), String>>) {
    let (client, mut peer) = tokio::io::duplex(128 * 1024);
    let upload = tokio::spawn(async move {
        let session = SftpSession::new_with_config(
            client,
            Config {
                max_concurrent_writes: 1,
                request_timeout_secs: timeout_secs,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let file = session.create("remote").await.unwrap();
        let data = vec![42; size];
        handle
            .run_controlled(
                copy_upload(data.as_slice(), file, Path::new("local"), "remote", |_| {}),
                || paused.notify_one(),
            )
            .await
    });
    assert!(matches!(receive(&mut peer).await, Packet::Init(_)));
    send(&mut peer, Packet::Version(Version::new())).await;
    let Packet::Open(open) = receive(&mut peer).await else {
        panic!("missing open")
    };
    send(
        &mut peer,
        Packet::Handle(Handle {
            id: open.id,
            handle: "file".into(),
        }),
    )
    .await;
    (peer, upload)
}

#[tokio::test]
async fn cancel_during_write_and_final_ack_closes_without_waiting() {
    for size in [CHUNK_SIZE, 1] {
        timeout(Duration::from_secs(3), async {
            let handle = Arc::new(TransferHandle::new());
            let paused = Arc::new(Notify::new());
            let (mut peer, task) = start_upload(handle.clone(), paused.clone(), size, 30).await;
            assert!(matches!(receive(&mut peer).await, Packet::Write(_)));
            handle.pause();
            paused.notified().await;
            handle.cancel();
            handle.resume();
            assert_eq!(task.await.unwrap().unwrap_err(), "transfer cancelled");
            assert!(matches!(receive(&mut peer).await, Packet::Close(_)));
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn resumed_partial_write_keeps_offsets_and_waits_for_close() {
    timeout(Duration::from_secs(3), async {
        let handle = Arc::new(TransferHandle::new());
        let paused = Arc::new(Notify::new());
        let (mut peer, task) = start_upload(handle.clone(), paused.clone(), CHUNK_SIZE, 30).await;
        let mut offset = 0;
        while offset < CHUNK_SIZE {
            let Packet::Write(write) = receive(&mut peer).await else {
                panic!("missing write")
            };
            assert_eq!(write.offset, offset as u64);
            if offset == 0 {
                handle.pause();
                paused.notified().await;
            }
            send(&mut peer, Packet::error(write.id, StatusCode::Ok)).await;
            if offset == 0 {
                assert!(
                    timeout(Duration::from_millis(50), receive(&mut peer))
                        .await
                        .is_err()
                );
                handle.resume();
            }
            offset += write.data.len();
        }
        assert_eq!(offset, CHUNK_SIZE);
        let Packet::Close(close) = receive(&mut peer).await else {
            panic!("missing close")
        };
        assert!(!task.is_finished());
        send(&mut peer, Packet::error(close.id, StatusCode::Ok)).await;
        task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn lost_write_ack_and_disconnected_transport_are_bounded_failures() {
    for disconnect in [false, true] {
        timeout(Duration::from_secs(4), async {
            let (mut peer, task) = start_upload(
                Arc::new(TransferHandle::new()),
                Arc::default(),
                CHUNK_SIZE,
                if disconnect { 30 } else { 1 },
            )
            .await;
            assert!(matches!(receive(&mut peer).await, Packet::Write(_)));
            if disconnect {
                peer.shutdown().await.unwrap();
            }
            let error = task.await.unwrap().unwrap_err();
            assert!(error.contains("SFTP write remote"), "{error}");
            assert!(
                super::super::connection::is_disconnect_error(&error),
                "{error}"
            );
            if !disconnect {
                assert!(error.contains("Timeout"), "{error}");
            }
        })
        .await
        .unwrap();
    }
}
