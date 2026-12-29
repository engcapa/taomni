use super::write_reviewed;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, duplex};

const INPUT: &[u8] = br#"{"id":4,"method":"session/prompt"}"#;

#[tokio::test]
async fn r646_write_rechecks_after_a_stalled_pipe_before_publishing_the_last_json_byte() {
    let (mut sender, mut receiver) = duplex(INPUT.len() - 1);
    let checks = AtomicUsize::new(0);
    let current = AtomicBool::new(true);
    let stopped = AtomicBool::new(false);
    let check = || {
        checks.fetch_add(1, Ordering::AcqRel);
        current.load(Ordering::Acquire)
    };
    let mut written = Box::pin(write_reviewed(&mut sender, INPUT, &stopped, &check));
    std::future::poll_fn(|cx| {
        use std::future::Future;
        assert!(written.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    assert!(checks.load(Ordering::Acquire) >= 2);
    current.store(false, Ordering::Release);
    let mut prefix = vec![0; INPUT.len() - 1];
    receiver.read_exact(&mut prefix).await.unwrap();
    assert_eq!(prefix, &INPUT[..INPUT.len() - 1]);
    assert!(!written.await);
    drop(sender);
    receiver.read_to_end(&mut prefix).await.unwrap();
    assert!(serde_json::from_slice::<serde_json::Value>(&prefix).is_err());
    assert!(!prefix.contains(&b'\n'));
    assert!(checks.load(Ordering::Acquire) >= 3);
}

#[tokio::test]
async fn r646_only_a_current_decision_writes_the_complete_single_line_to_the_original_stream() {
    for (payload, authorized, stopped, accepted) in [
        (INPUT, true, false, true),
        (INPUT, false, false, false),
        (INPUT, true, true, false),
        (&INPUT[..INPUT.len() - 1], true, false, false),
        (b"{}\n{}".as_slice(), true, false, false),
        (b"{}\r{}".as_slice(), true, false, false),
    ] {
        let (mut sender, mut receiver) = duplex(128);
        let sent = write_reviewed(&mut sender, payload, &AtomicBool::new(stopped), &|| {
            authorized
        })
        .await;
        assert_eq!(sent, accepted);
        drop(sender);
        let mut output = vec![];
        receiver.read_to_end(&mut output).await.unwrap();
        if accepted {
            assert_eq!(output, [INPUT, b"\n"].concat());
        } else {
            assert!(output.is_empty());
        }
    }
}
