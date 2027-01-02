//! Direct egress resolves once and dials only addresses in that vetted answer.
use super::WebPolicy;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use taomni_browser_routing::{browser_web, public_web};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

fn checked(
    answer: impl Iterator<Item = SocketAddr>,
    port: u16,
    policy: WebPolicy,
) -> io::Result<Vec<SocketAddr>> {
    let controls = browser_web::reserved_loopback_ports();
    let mut addresses = Vec::new();
    for address in answer {
        let admitted = match policy {
            WebPolicy::PublicProbe => public_web::public_ip(address.ip()),
            WebPolicy::Browser => browser_web::peer(address, &controls),
        };
        if address.port() != port || !admitted {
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

pub(super) async fn open(host: &str, port: u16, policy: WebPolicy) -> io::Result<TcpStream> {
    if !policy.accepts(host, port) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    timeout(super::CONNECT_TIMEOUT, async {
        let name = host.trim_end_matches('.');
        let addresses = if name == "localhost" || name.ends_with(".localhost") {
            // RFC 6761 names stay on this machine even if the system resolver
            // has a search suffix, no hosts entry or a wildcard DNS response.
            let local = [
                SocketAddr::new(std::net::Ipv4Addr::LOCALHOST.into(), port),
                SocketAddr::new(std::net::Ipv6Addr::LOCALHOST.into(), port),
            ];
            checked(local.into_iter(), port, policy)?
        } else {
            checked(lookup_host((host, port)).await?, port, policy)?
        };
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
    fn ordinary_web_pins_local_answers_without_permitting_control_services() {
        let laptop = "10.0.0.4:443".parse().unwrap();
        let local = "[::1]:443".parse().unwrap();
        assert_eq!(
            checked([local, laptop].into_iter(), 443, WebPolicy::Browser).unwrap(),
            vec![laptop, local]
        );
        for address in [
            "169.254.169.254:443",
            "127.0.0.1:1980",
            "[::ffff:7f00:1]:1980",
            "[::]:443",
        ] {
            let addr: SocketAddr = address.parse().unwrap();
            assert!(checked([addr].into_iter(), addr.port(), WebPolicy::Browser).is_err());
        }
        let metadata = "169.254.169.254:443".parse().unwrap();
        assert!(checked([local, metadata].into_iter(), 443, WebPolicy::Browser).is_err());
    }
    #[test]
    fn never_dial_a_mixed_or_substituted_answer() {
        let public = "1.1.1.1:443".parse().unwrap();
        assert_eq!(
            checked([public, public].into_iter(), 443, WebPolicy::PublicProbe).unwrap(),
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
            assert!(checked([public, invalid].into_iter(), 443, WebPolicy::PublicProbe).is_err());
        }
        assert!(checked(std::iter::empty(), 443, WebPolicy::PublicProbe).is_err());
    }
}
