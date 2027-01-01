//! Direct egress resolves once and dials only addresses in that vetted answer.
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use taomni_browser_routing::public_web;
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

fn checked(answer: impl Iterator<Item = SocketAddr>, port: u16) -> io::Result<Vec<SocketAddr>> {
    let mut addresses = Vec::new();
    for address in answer {
        if address.port() != port || !public_web::public_ip(address.ip()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if addresses.len() < 16 && !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    if addresses.is_empty() {
        return Err(io::ErrorKind::AddrNotAvailable.into());
    }
    addresses.sort_by_key(|addr| addr.is_ipv6());
    Ok(addresses)
}

pub(super) async fn open(host: &str, port: u16) -> io::Result<TcpStream> {
    if !public_web::endpoint(host, port) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    timeout(super::CONNECT_TIMEOUT, async {
        let addresses = checked(lookup_host((host, port)).await?, port)?;
        for address in addresses {
            if let Ok(Ok(stream)) =
                timeout(Duration::from_secs(3), TcpStream::connect(address)).await
                && stream.peer_addr()? == address
            {
                return Ok(stream);
            }
        }
        Err(io::ErrorKind::NotConnected.into())
    })
    .await
    .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_dial_a_mixed_or_substituted_answer() {
        let public = "1.1.1.1:443".parse().unwrap();
        assert_eq!(
            checked([public, public].into_iter(), 443).unwrap(),
            vec![public]
        );
        for ip in [
            "127.0.0.1:443",
            "[::ffff:10.1.2.3]:443",
            "1.1.1.1:80",
            "[::1]:443",
            "169.254.169.254:443",
        ] {
            let invalid = ip.parse().unwrap();
            assert!(checked([public, invalid].into_iter(), 443).is_err());
        }
        assert!(checked(std::iter::empty(), 443).is_err());
    }
}
