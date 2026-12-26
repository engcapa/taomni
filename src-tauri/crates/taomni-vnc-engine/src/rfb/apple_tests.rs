use super::*;
use crate::apple_clipboard::{
    MISC_STATUS_CLIPBOARD_CHANGED, MSG_APPLE_AUTO_PASTEBOARD, MSG_APPLE_CLIPBOARD_FETCH,
    MSG_APPLE_CLIPBOARD_SEND, MSG_APPLE_MISC_STATUS, MSG_APPLE_VIEWER_INFO, build_clipboard_send,
    parse_clipboard_send,
};
use crate::clipboard::ClipboardFormats;
use crate::limits::DecodeLimits;
use crate::policy::VncSecurityPolicy;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

fn loopback_writer(apple_rfb: bool) -> (RfbWriter, TcpListener) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let stream = TcpStream::connect(address).unwrap();
    let mut connection = RfbConnection::new_stream(
        stream,
        Duration::from_secs(2),
        DecodeLimits::default(),
        VncSecurityPolicy::AllowNone,
        8,
        apple_rfb,
        None,
        None,
    )
    .unwrap();
    connection.width = 100;
    connection.height = 100;
    let writer = connection.take_writer().unwrap();
    (writer, listener)
}

#[test]
fn apple_rfb_translates_pointer_buttons_and_wheel_to_apple_messages() {
    let (mut writer, listener) = loopback_writer(true);
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();

        // Left is unchanged in Apple numbering.
        let mut msg = [0u8; 6];
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 1, 0, 10, 0, 20]);

        // Standard right (bit 2) becomes Apple right (bit 1).
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 2, 0, 10, 0, 20]);

        // Standard middle (bit 1) becomes Apple middle (bit 2).
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 4, 0, 10, 0, 20]);

        // Wheel down carries no wheel bit in the pointer event; the notch
        // arrives as an Apple 0x17 ScrollWheel message.
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 0, 0, 10, 0, 20]);
        let mut wheel = [0u8; 58];
        stream.read_exact(&mut wheel).unwrap();
        assert_eq!(&wheel[0..8], &[0x17, 0, 0, 54, 0, 1, 0, 11]);
        assert_eq!(i16::from_be_bytes([wheel[8], wheel[9]]), 0); // x line
        assert_eq!(i16::from_be_bytes([wheel[10], wheel[11]]), -1); // y line
        assert_eq!(
            i32::from_be_bytes([wheel[30], wheel[31], wheel[32], wheel[33]]),
            -10
        ); // y points
        assert_eq!(&wheel[38..54], &[0u8; 16]); // phases, count, flags
        assert_eq!(&wheel[54..58], &[0, 10, 0, 20]);

        // The release after the notch sends no second scroll.
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 0, 0, 10, 0, 20]);
    });

    writer.send_pointer_event(10, 20, 0x01).unwrap();
    writer.send_pointer_event(10, 20, 0x04).unwrap();
    writer.send_pointer_event(10, 20, 0x02).unwrap();
    writer.send_pointer_event(10, 20, 0x10).unwrap();
    writer.send_pointer_event(10, 20, 0x00).unwrap();
    server.join().unwrap();
}

#[test]
fn standard_rfb_keeps_raw_pointer_masks_and_wheel_bits() {
    let (mut writer, listener) = loopback_writer(false);
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut msg = [0u8; 6];
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 4, 0, 10, 0, 20]); // standard right stays bit 2
        stream.read_exact(&mut msg).unwrap();
        assert_eq!(msg, [5, 0x10, 0, 10, 0, 20]); // standard wheel button
    });

    writer.send_pointer_event(10, 20, 0x04).unwrap();
    writer.send_pointer_event(10, 20, 0x10).unwrap();
    server.join().unwrap();
}

#[test]
fn apple_rfb_bidirectional_clipboard_exchange() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();

        let mut viewer_info = [0u8; 4 + 0x3E];
        stream.read_exact(&mut viewer_info).unwrap();
        assert_eq!(viewer_info[0], MSG_APPLE_VIEWER_INFO);
        let mut auto_pb = [0u8; 8];
        stream.read_exact(&mut auto_pb).unwrap();
        assert_eq!(auto_pb[0], MSG_APPLE_AUTO_PASTEBOARD);
        assert_eq!(auto_pb[3], 1);

        // 0x14 MiscStatus: [0x14, 0, len_hi, len_lo, body...] with u16 cmd at body[2..4]
        let mut heartbeat = [0u8; 16];
        heartbeat[0] = MSG_APPLE_MISC_STATUS;
        heartbeat[2..4].copy_from_slice(&12u16.to_be_bytes());
        heartbeat[6..8].copy_from_slice(&4u16.to_be_bytes());
        stream.write_all(&heartbeat).unwrap();

        let mut changed = [0u8; 16];
        changed[0] = MSG_APPLE_MISC_STATUS;
        changed[2..4].copy_from_slice(&12u16.to_be_bytes());
        changed[6..8].copy_from_slice(&MISC_STATUS_CLIPBOARD_CHANGED.to_be_bytes());
        stream.write_all(&changed).unwrap();

        let mut fetch = [0u8; 8];
        stream.read_exact(&mut fetch).unwrap();
        assert_eq!(fetch[0], MSG_APPLE_CLIPBOARD_FETCH);
        let server_clip = build_clipboard_send(
            &ClipboardFormats {
                text: Some("from macOS 你好 🍎".into()),
                html: None,
                rtf: None,
            },
            &DecodeLimits::default(),
        )
        .unwrap()
        .unwrap();
        stream.write_all(&server_clip).unwrap();

        let mut header = [0u8; 16];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], MSG_APPLE_CLIPBOARD_SEND);
        let promise = header[2];
        let uncomp_len = u32::from_be_bytes([header[8], header[9], header[10], header[11]]);
        let comp_len =
            u32::from_be_bytes([header[12], header[13], header[14], header[15]]) as usize;
        let mut payload = vec![0u8; comp_len];
        stream.read_exact(&mut payload).unwrap();
        let decoded = parse_clipboard_send(promise, uncomp_len, &payload, &DecodeLimits::default())
            .unwrap()
            .unwrap();
        assert_eq!(decoded.text.as_deref(), Some("from Windows 中文 🚀"));
    });

    let stream = TcpStream::connect(address).unwrap();
    let mut connection = RfbConnection::new_stream(
        stream,
        Duration::from_secs(2),
        DecodeLimits::default(),
        VncSecurityPolicy::AllowNone,
        8,
        true,
        None,
        None,
    )
    .unwrap();
    assert!(connection.apple_rfb());
    assert_eq!(connection.protocol_version(), "3.889");

    connection.send_apple_viewer_info().unwrap();
    connection.send_apple_auto_pasteboard(true).unwrap();
    let mut writer = connection.take_writer().unwrap();
    assert!(writer.apple_rfb());

    match connection.read_server_message().unwrap() {
        ServerMessage::SetColourMapEntries => {}
        ServerMessage::AppleClipboardChanged => {}
        other => panic!("unexpected message for heartbeat: {other:?}"),
    }
    match connection.read_server_message().unwrap() {
        ServerMessage::AppleClipboardChanged => {}
        other => panic!("expected AppleClipboardChanged, got {other:?}"),
    }
    writer.send_apple_clipboard_fetch().unwrap();
    match connection.read_server_message().unwrap() {
        ServerMessage::AppleClipboardData(formats) => {
            assert_eq!(formats.text.as_deref(), Some("from macOS 你好 🍎"));
        }
        other => panic!("expected AppleClipboardData, got {other:?}"),
    }

    writer
        .send_apple_clipboard_send(&ClipboardFormats {
            text: Some("from Windows 中文 🚀".into()),
            html: None,
            rtf: None,
        })
        .unwrap();

    server.join().unwrap();
}

#[test]
#[ignore = "requires TAOMNI_VNC_LIVE_MAC_HOST, TAOMNI_VNC_LIVE_MAC_USER, TAOMNI_VNC_LIVE_MAC_PASSWORD"]
fn live_macos_apple_rfb_bidirectional_clipboard() {
    use crate::quality::{QualityController, VncPictureQuality};

    let host = std::env::var("TAOMNI_VNC_LIVE_MAC_HOST").expect("TAOMNI_VNC_LIVE_MAC_HOST");
    let port: u16 = std::env::var("TAOMNI_VNC_LIVE_MAC_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5900);
    let user = std::env::var("TAOMNI_VNC_LIVE_MAC_USER").expect("TAOMNI_VNC_LIVE_MAC_USER");
    let pass = std::env::var("TAOMNI_VNC_LIVE_MAC_PASSWORD").expect("TAOMNI_VNC_LIVE_MAC_PASSWORD");

    let connect = || -> (RfbConnection, RfbWriter) {
        let mut conn = RfbConnection::connect(&host, port).unwrap();
        let init = conn
            .authenticate_with_policy(
                Some(&user),
                Some(&pass),
                VncSecurityPolicy::PreferEncryption,
            )
            .unwrap();
        assert!(conn.apple_rfb(), "expected RFB 003.889 from macOS server");
        assert!(init.width > 0 && init.height > 0);
        let profile = QualityController::new(VncPictureQuality::Automatic)
            .applied()
            .clone();
        conn.set_pixel_format(profile.pixel_format).unwrap();
        conn.set_encodings(&profile.encodings).unwrap();
        conn.send_apple_viewer_info().unwrap();
        conn.send_apple_auto_pasteboard(true).unwrap();
        conn.request_update(false).unwrap();
        let writer = conn.take_writer().unwrap();
        (conn, writer)
    };

    let (mut conn_a, mut writer_a) = connect();
    let (_conn_b, mut writer_b) = connect();

    let probe = "Taomni Rust macOS clipboard 双向测试 🚀";
    writer_b
        .send_apple_clipboard_send(&ClipboardFormats {
            text: Some(probe.into()),
            html: None,
            rtf: None,
        })
        .unwrap();

    let mut got_fbu = false;
    let mut got_text: Option<String> = None;
    for _ in 0..32 {
        match conn_a.read_server_message().unwrap() {
            ServerMessage::FramebufferUpdate { rects, .. } => {
                if !rects.is_empty() {
                    got_fbu = true;
                }
            }
            ServerMessage::AppleClipboardChanged => {
                writer_a.send_apple_clipboard_fetch().unwrap();
            }
            ServerMessage::AppleClipboardData(formats) => {
                got_text = formats.text;
                if got_fbu {
                    break;
                }
            }
            _ => {}
        }
        if got_fbu && got_text.is_some() {
            break;
        }
    }
    assert!(got_fbu, "expected at least one framebuffer update");
    assert_eq!(got_text.as_deref(), Some(probe));
}
