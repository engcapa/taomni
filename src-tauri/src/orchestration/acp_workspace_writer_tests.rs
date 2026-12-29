//! Exercise the exact queue writer with no child, socket or native object.
use super::*;
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::AsyncWrite;

struct Capture {
    data: Vec<u8>,
    cancel: Arc<AtomicBool>,
    after: usize,
    writes: usize,
    flushed: bool,
}

impl Capture {
    fn new(cancel: Arc<AtomicBool>, after: usize) -> Self {
        Self {
            data: Vec::new(),
            cancel,
            after,
            writes: 0,
            flushed: false,
        }
    }
}

impl AsyncWrite for Capture {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.data.extend_from_slice(buf);
        self.writes += 1;
        if self.writes == self.after {
            self.cancel.store(false, Ordering::Release);
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.flushed = true;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

const PROMPT: &[u8] = br#"{"id":3,"method":"session/prompt"}"#;
const SNAPSHOT: &[u8] =
    br#"{"version":1,"entries":[{"ordinal":1,"text":"a"},{"ordinal":2,"text":"b"}]}"#;

fn packet() -> WorkspacePrelude {
    WorkspacePrelude {
        bytes: zeroize::Zeroizing::new(SNAPSHOT.to_vec()),
        live: Arc::new(AtomicBool::new(true)),
    }
}

#[tokio::test]
async fn r431_writer_keeps_private_data_separate_from_the_ordinary_prompt() {
    let prelude = packet();
    let stopped = AtomicBool::new(false);
    let mut stream = Capture::new(prelude.live.clone(), 0);
    assert!(write_packet(&mut stream, PROMPT, Some(&prelude), &stopped).await);
    let wire = [
        b"\0taomni.reviewed-workspace.v1\n".as_slice(),
        SNAPSHOT,
        b"\n",
        PROMPT,
        b"\n",
    ]
    .concat();
    assert!(stream.flushed);
    assert_eq!(stream.data, wire);
    let mut plain = Capture::new(prelude.live.clone(), 0);
    assert!(write_packet(&mut plain, PROMPT, None, &stopped).await);
    assert_eq!(plain.data, [PROMPT, b"\n"].concat());
    assert!(plain.flushed);
}

#[tokio::test]
async fn r431_writer_withholds_final_delimiter_on_late_cancel_or_stop() {
    for after in 0..=4 {
        let prelude = packet();
        let mut stream = Capture::new(prelude.live.clone(), after);
        assert!(
            !write_packet(
                &mut stream,
                PROMPT,
                Some(&prelude),
                &AtomicBool::new(after == 0)
            )
            .await
        );
        assert!(!stream.flushed);
        assert_eq!(stream.writes, after);
        assert!(!stream.data.ends_with(&[PROMPT, b"\n"].concat()));
    }
}
