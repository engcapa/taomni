use super::SshHandler;
use super::configuration::build_client_config;
use crate::terminal::network::NetworkSettings;
use russh::compression::{Compress, Compression, Decompress, ZLIB_LEGACY};
use russh::keys::{Algorithm, PrivateKey};
use russh::{Channel, ChannelId, client, server};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::time::{Duration, timeout};

#[test]
fn incompressible_packets_round_trip() {
    let mut tx = Compress::None;
    let mut rx = Decompress::None;
    Compression::ZlibOpenSSH.init_compress(&mut tx);
    Compression::ZlibOpenSSH.init_decompress(&mut rx);

    // Deterministic noise on one continuous SSH stream. A short flush can
    // corrupt the next packet even when the current one decodes completely.
    let mut seed = 42u32;
    for size in [128, 32777, 32768, 65536, 32777] {
        let payload: Vec<_> = (0..size)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as u8
            })
            .collect();
        let mut packet = vec![0; 5];
        let len = tx.compress_into(&payload, &mut packet, 5).unwrap();
        assert_eq!(packet.len(), 5 + len);
        let mut out = Vec::new();
        let decoded = rx.decompress(&packet[5..], &mut out).unwrap();
        assert_eq!(decoded.len(), size);
        assert!(decoded == payload, "corrupt {size}-byte packet");
    }
}

struct Peer {
    opened: Option<oneshot::Sender<Channel<server::Msg>>>,
    adjustments: Arc<AtomicUsize>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_none(&mut self, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        let _ = self.opened.take().unwrap().send(channel);
        Ok(())
    }

    fn adjust_window(&mut self, _: ChannelId, current: u32) -> u32 {
        self.adjustments.fetch_add(1, Ordering::Relaxed);
        current
    }
}

async fn exercise_channel(maximum_packet_size: u32) {
    let (client_io, server_io) = tokio::io::duplex(4096);
    let (opened, remote) = oneshot::channel();
    let adjustments = Arc::new(AtomicUsize::new(0));
    let peer = Peer {
        opened: Some(opened),
        adjustments: adjustments.clone(),
    };
    let mut config = server::Config {
        keys: vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()],
        maximum_packet_size,
        window_size: 65536,
        ..Default::default()
    };
    config.preferred.compression = vec![ZLIB_LEGACY].into();
    let settings = NetworkSettings {
        compression: true,
        ..Default::default()
    };
    let handler = SshHandler {
        output_tx: Default::default(),
        x11: None,
    };
    let (server, client) = tokio::join!(
        server::run_stream(Arc::new(config), server_io, peer),
        client::connect_stream(
            build_client_config(Some(&settings)).unwrap(),
            client_io,
            handler
        ),
    );
    let _running = server.unwrap();
    let mut client = client.unwrap();
    assert!(client.authenticate_none("test").await.unwrap().success());
    let opened = client.channel_open_session().await;
    if maximum_packet_size == 0 {
        assert!(opened.is_err(), "invalid channel confirmation was accepted");
        return;
    }
    let mut writer = opened.unwrap().into_stream();
    let mut reader = remote.await.unwrap().into_stream();
    let payload: Vec<_> = (0..524288).map(|i| (i % 251) as u8).collect();
    let mut received = vec![0; payload.len()];
    tokio::try_join!(writer.write_all(&payload), reader.read_exact(&mut received)).unwrap();
    assert!(received == payload);
    assert!(adjustments.load(Ordering::Relaxed) > 1);
}

#[tokio::test]
async fn rejects_zero_maximum_packet_size_without_stalling() {
    timeout(Duration::from_secs(10), exercise_channel(0))
        .await
        .unwrap();
}

#[tokio::test]
async fn compressed_writes_cross_multiple_window_adjustments() {
    timeout(Duration::from_secs(10), exercise_channel(32768))
        .await
        .unwrap();
}
