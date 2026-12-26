//! Feed bytes already read for admission into the normal HTTP decoder. Only
//! native socket progress extends the caller's idle budget.
use bytes::{Buf, Bytes};
use std::{
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(crate) struct Replayed<S> {
    pub io: S,
    pub prefix: Bytes,
    pub touch: Arc<dyn Fn() + Send + Sync>,
}
impl<S: AsyncRead + Unpin> AsyncRead for Replayed<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.prefix.is_empty() && out.remaining() > 0 {
            let n = out.remaining().min(self.prefix.len());
            out.put_slice(&self.prefix[..n]);
            self.prefix.advance(n);
            return Poll::Ready(Ok(()));
        }
        let before = out.filled().len();
        let res = Pin::new(&mut self.io).poll_read(cx, out);
        if matches!(res, Poll::Ready(Ok(()))) && out.filled().len() > before {
            (self.touch)()
        }
        res
    }
}
impl<S: AsyncWrite + Unpin> AsyncWrite for Replayed<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let res = Pin::new(&mut self.io).poll_write(cx, data);
        if matches!(res,Poll::Ready(Ok(n)) if n>0) {
            (self.touch)()
        }
        res
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
