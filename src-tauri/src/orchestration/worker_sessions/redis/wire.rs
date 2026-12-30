//! The session accepts only the RESP2 scalar replies used by this broker.
//! Reject arrays, server errors, redirection and oversize bulk strings
//! before allocating a response. No server-provided diagnostics escape.
use super::{Failure::*, Result};
use std::io::Write;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

pub(super) enum Scalar {
    Ok,
    Exists(bool),
    Bulk(Zeroizing<Vec<u8>>),
}

pub(super) fn encode(fields: &[&str]) -> Result<Zeroizing<Vec<u8>>> {
    if fields.is_empty() || fields.len() > 12 || fields.iter().any(|s| s.len() > 4096) {
        return Err(Failed);
    }
    let mut out = Zeroizing::new(Vec::with_capacity(
        256 + fields.iter().map(|s| s.len()).sum::<usize>(),
    ));
    write!(&mut *out, "*{}\r\n", fields.len()).map_err(|_| Failed)?;
    for field in fields {
        write!(&mut *out, "${}\r\n", field.len()).map_err(|_| Failed)?;
        out.extend_from_slice(field.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    Ok(out)
}

pub(super) async fn receive(reader: &mut (impl AsyncRead + Unpin), max: usize) -> Result<Scalar> {
    if max > 65536 {
        return Err(Failed);
    }
    let mut header = [0u8; 16];
    let mut len = 0;
    while len < header.len() {
        let byte = reader.read_u8().await.map_err(|_| Unconfirmed)?;
        if len == 0 && !matches!(byte, b'+' | b':' | b'$') {
            return Err(Failed);
        }
        header[len] = byte;
        len += 1;
        if byte == b'\n' {
            break;
        }
    }
    let line = header[..len].strip_suffix(b"\r\n").ok_or(Failed)?;
    match line {
        b"+OK" => return Ok(Scalar::Ok),
        b":0" => return Ok(Scalar::Exists(false)),
        b":1" => return Ok(Scalar::Exists(true)),
        _ => {}
    }
    let size = line.strip_prefix(b"$").ok_or(Failed)?;
    if size.is_empty()
        || size.len() > 5
        || size.len() > 1 && size[0] == b'0'
        || !size.iter().all(u8::is_ascii_digit)
    {
        return Err(Failed);
    }
    let n = size
        .iter()
        .fold(0usize, |n, x| 10 * n + usize::from(x - b'0'));
    if n > max {
        return Err(Failed);
    }
    let mut bytes = Zeroizing::new(vec![0; n + 2]);
    reader
        .read_exact(&mut bytes)
        .await
        .map_err(|_| Unconfirmed)?;
    if !bytes.ends_with(b"\r\n") {
        return Err(Failed);
    }
    bytes.truncate(n);
    Ok(Scalar::Bulk(bytes))
}

pub(super) async fn send(out: &mut (impl AsyncWrite + Unpin), words: &[&str]) -> Result<()> {
    let data = encode(words)?;
    out.write_all(&data).await.map_err(|_| Unconfirmed)?;
    out.flush().await.map_err(|_| Unconfirmed)
}

pub(super) async fn exact(reader: &mut (impl AsyncRead + Unpin), expected: &[u8]) -> Result<()> {
    // An aborted EXEC may be shorter than the expected nested header.
    // Reject the first mismatch without waiting on a still-open stream.
    for byte in expected {
        if reader.read_u8().await.map_err(|_| Unconfirmed)? != *byte {
            return Err(Failed);
        }
    }
    Ok(())
}

pub(super) async fn exchange<T: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut T,
    fields: &[&str],
    max: usize,
) -> Result<Scalar> {
    send(channel, fields).await?;
    receive(channel, max).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn r136_bounded_resp2_rejects_redirects_oversize_malformed_arrays_and_errors() {
        let packet = encode(&["GETRANGE", "a\r\nb", "0", "5"]).unwrap();
        assert_eq!(
            packet.as_slice(),
            b"*4\r\n$8\r\nGETRANGE\r\n$4\r\na\r\nb\r\n$1\r\n0\r\n$1\r\n5\r\n"
        );
        assert!(encode(&[]).is_err());
        assert!(encode(&[&"a".repeat(4097)]).is_err());
        for mut data in [
            b"-MOVED 5 host:9\r\n".as_slice(),
            b"*-1\r\n",
            b"*1\r\n+OK\r\n",
            b"$99999\r\n",
            b"$-1\r\n",
            b"$06\r\n",
            b"$3\r\nyes\rX",
            b"$3\r\ny",
            b"+ok\r\n",
            b"+OK\n",
            b":2\r\n",
            b"$7\r\n1234567\r\n",
            b"$1000000000000000\r\n",
        ] {
            assert!(receive(&mut data, 6).await.is_err());
        }
        let mut input = b"+OK\r\n:1\r\n:0\r\n$4\r\ntrue\r\n".as_slice();
        assert!(matches!(receive(&mut input, 0).await, Ok(Scalar::Ok)));
        assert!(matches!(
            receive(&mut input, 0).await,
            Ok(Scalar::Exists(true))
        ));
        assert!(matches!(
            receive(&mut input, 0).await,
            Ok(Scalar::Exists(false))
        ));
        assert!(matches!(receive(&mut input,4).await,Ok(Scalar::Bulk(v)) if v.as_slice()==b"true"));
        assert!(input.is_empty());
    }
}
