//! Fixed, read-only transaction. WATCH precedes every size check. A write,
//! deletion, expiration or type change after WATCH aborts EXEC. A failed or
//! cancelled step drops the dedicated TLS connection. There is no retry,
//! script, general transaction command, scan or unguarded HGET fallback.
use super::super::{
    Failure::*,
    Result, Scalar, boolean,
    wire::{encode, exchange, receive},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

async fn send(out: &mut (impl AsyncWrite + Unpin), words: &[&str]) -> Result<()> {
    let data = encode(words)?;
    out.write_all(&data).await.map_err(|_| Unconfirmed)?;
    out.flush().await.map_err(|_| Unconfirmed)
}

async fn exact(reader: &mut (impl AsyncRead + Unpin), expected: &[u8]) -> Result<()> {
    let mut bytes = Zeroizing::new(vec![0; expected.len()]);
    reader
        .read_exact(&mut bytes)
        .await
        .map_err(|_| Unconfirmed)?;
    if bytes.as_slice() != expected {
        return Err(Failed);
    }
    Ok(())
}

pub(super) async fn read<T: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut T,
    key: &str,
    fields: &[String],
    live: impl Fn() -> Result<()>,
) -> Result<Zeroizing<Vec<u8>>> {
    if !super::selection(key, fields) {
        return Err(Failed);
    }
    live()?;
    if !matches!(exchange(channel, &["WATCH", key], 0).await?, Scalar::Ok) {
        return Err(Failed);
    }
    // A missing field, a length outside 4 or 5, or a malformed RESP2
    // integer never causes even a single HGET to be sent.
    let mut lengths = Zeroizing::new(Vec::with_capacity(fields.len()));
    for field in fields {
        live()?;
        send(channel, &["HSTRLEN", key, field]).await?;
        let mut line = [0u8; 4];
        channel
            .read_exact(&mut line)
            .await
            .map_err(|_| Unconfirmed)?;
        lengths.push(match &line {
            b":4\r\n" => 4usize,
            b":5\r\n" => 5usize,
            _ => return Err(Failed),
        });
    }
    live()?;
    if !matches!(exchange(channel, &["MULTI"], 0).await?, Scalar::Ok) {
        return Err(Failed);
    }
    for field in fields {
        live()?;
        send(channel, &["HGET", key, field]).await?;
        exact(channel, b"+QUEUED\r\n").await?;
    }
    live()?;
    send(channel, &["EXEC"]).await?;
    // The ordinary scalar reader still rejects all arrays. Only this
    // single header, with the exact approved item count, is accepted.
    exact(channel, format!("*{}\r\n", fields.len()).as_bytes()).await?;
    let mut result = Zeroizing::new(Vec::with_capacity(fields.len()));
    for &n in lengths.iter() {
        live()?;
        let Scalar::Bulk(bytes) = receive(channel, n).await? else {
            return Err(Failed);
        };
        if bytes.len() != n {
            return Err(Failed);
        }
        result.push(u8::from(boolean(&bytes)?));
    }
    live()?;
    Ok(result)
}
