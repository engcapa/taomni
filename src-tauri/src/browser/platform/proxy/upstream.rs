//! Upstream side of the loopback proxy: HTTP CONNECT tunnels with Basic
//! `Proxy-Authorization` and SOCKS5 (RFC 1928 / RFC 1929) tunnels with
//! username/password auth. Target hostnames are sent as domains so DNS is
//! resolved by the proxy.

use super::forward::{host_without_brackets, read_head};
use super::{
    CONNECT_TIMEOUT, HANDSHAKE_TIMEOUT, HEAD_TIMEOUT, MAX_HEAD_BYTES, UpstreamProxy, basic_header,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub(super) async fn connect_upstream(upstream: &UpstreamProxy) -> std::io::Result<TcpStream> {
    let stream = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((upstream.host.as_str(), upstream.port)),
    )
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "upstream-connect"))??;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

async fn read_exact_timeout(stream: &mut TcpStream, buffer: &mut [u8]) -> std::io::Result<()> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.read_exact(buffer))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "socks-timeout"))??;
    Ok(())
}

/// Open an HTTP tunnel through an upstream HTTP proxy using CONNECT and
/// `Proxy-Authorization: Basic` when credentials are configured. Returns the
/// upstream stream plus any bytes received after the response headers.
pub(super) async fn http_open_tunnel(
    upstream: &UpstreamProxy,
    target: &str,
) -> std::io::Result<(TcpStream, Vec<u8>)> {
    let mut stream = connect_upstream(upstream).await?;
    let mut request =
        format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Connection: keep-alive\r\n");
    if upstream.has_credentials() {
        request.push_str(&format!(
            "Proxy-Authorization: {}\r\n",
            basic_header(&upstream.username, &upstream.password)
        ));
    }
    request.push_str("\r\n");
    tokio::time::timeout(HEAD_TIMEOUT, stream.write_all(request.as_bytes()))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "upstream-write"))??;
    let Some((head, leftover)) = read_head(&mut stream, MAX_HEAD_BYTES).await? else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "upstream-head",
        ));
    };
    let status_line = String::from_utf8_lossy(&head)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let mut parts = status_line.split_whitespace();
    let is_ok = parts
        .next()
        .is_some_and(|version| version.starts_with("HTTP/"))
        && parts.next() == Some("200");
    if !is_ok {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "upstream-connect",
        ));
    }
    Ok((stream, leftover))
}

/// Open a tunnel through an upstream SOCKS5 proxy (RFC 1928 + RFC 1929).
/// Target hostnames are sent as domains so DNS resolution happens at the proxy.
pub(super) async fn socks5_open_tunnel(
    upstream: &UpstreamProxy,
    host: &str,
    port: u16,
) -> std::io::Result<TcpStream> {
    let mut stream = connect_upstream(upstream).await?;
    let with_auth = upstream.has_credentials();
    let greeting: [u8; 4] = if with_auth {
        [0x05, 0x02, 0x00, 0x02]
    } else {
        [0x05, 0x01, 0x00, 0x00]
    };
    let greeting_len = if with_auth { 4 } else { 3 };
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        stream.write_all(&greeting[..greeting_len]),
    )
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "socks-timeout"))??;
    let mut reply = [0u8; 2];
    read_exact_timeout(&mut stream, &mut reply).await?;
    if reply[0] != 0x05 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "socks-version",
        ));
    }
    match reply[1] {
        0x00 => {}
        0x02 => {
            if !with_auth {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "socks-auth",
                ));
            }
            let user = upstream.username.as_bytes();
            let pass = upstream.password.as_bytes();
            if user.len() > 255 || pass.len() > 255 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "socks-auth",
                ));
            }
            let mut auth = Vec::with_capacity(3 + user.len() + pass.len());
            auth.push(0x01);
            auth.push(user.len() as u8);
            auth.extend_from_slice(user);
            auth.push(pass.len() as u8);
            auth.extend_from_slice(pass);
            tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.write_all(&auth))
                .await
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "socks-timeout")
                })??;
            let mut auth_reply = [0u8; 2];
            read_exact_timeout(&mut stream, &mut auth_reply).await?;
            if auth_reply[0] != 0x01 || auth_reply[1] != 0x00 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "socks-auth",
                ));
            }
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "socks-method",
            ));
        }
    }
    let bare_host = host_without_brackets(host);
    let mut request = vec![0x05, 0x01, 0x00];
    if let Ok(ip) = bare_host.parse::<std::net::Ipv4Addr>() {
        request.push(0x01);
        request.extend_from_slice(&ip.octets());
    } else if let Ok(ip) = bare_host.parse::<std::net::Ipv6Addr>() {
        request.push(0x04);
        request.extend_from_slice(&ip.octets());
    } else {
        if bare_host.is_empty() || bare_host.len() > 255 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "socks-host",
            ));
        }
        request.push(0x03);
        request.push(bare_host.len() as u8);
        request.extend_from_slice(bare_host.as_bytes());
    }
    request.extend_from_slice(&port.to_be_bytes());
    tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.write_all(&request))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "socks-timeout"))??;
    let mut head = [0u8; 4];
    read_exact_timeout(&mut stream, &mut head).await?;
    if head[0] != 0x05 || head[1] != 0x00 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "socks-connect",
        ));
    }
    let addr_len = match head[3] {
        0x01 => 4,
        0x04 => 16,
        0x03 => {
            let mut len = [0u8; 1];
            read_exact_timeout(&mut stream, &mut len).await?;
            len[0] as usize
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "socks-atyp",
            ));
        }
    };
    let mut discard = vec![0u8; addr_len + 2];
    read_exact_timeout(&mut stream, &mut discard).await?;
    Ok(stream)
}
