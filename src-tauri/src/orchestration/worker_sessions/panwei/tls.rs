//! Both authentication and CancelRequest use a hostname-verified connection
//! to the registered endpoint, under one CA and one exact leaf certificate.
//! Never inherit the desktop driver's TLS policy or the machine root store.
use super::{Failure, Review, Target, approved, transport};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_opengauss::tls::{ChannelBinding, TlsConnect, TlsStream};

fn trust_anchor(pem: &str, digest: &str) -> Result<Vec<u8>, Failure> {
    if pem.len() > 32 * 1024 || hex::encode(Sha256::digest(pem.as_bytes())) != digest {
        return Err(Failure::Permissions);
    }
    let mut lines = pem.lines();
    if lines.next() != Some("-----BEGIN CERTIFICATE-----")
        || lines.next_back() != Some("-----END CERTIFICATE-----")
    {
        return Err(Failure::Permissions);
    }
    let mut data = String::new();
    for line in lines {
        if line.is_empty()
            || line.len() > 128
            || !line
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        {
            return Err(Failure::Permissions);
        }
        data.push_str(line);
    }
    let der = STANDARD.decode(&data).map_err(|_| Failure::Permissions)?;
    if der.is_empty() || STANDARD.encode(&der) != data {
        return Err(Failure::Permissions);
    }
    Ok(der)
}

#[derive(Clone)]
pub(super) struct Trust {
    tls: tokio_native_tls::TlsConnector,
    hostname: String,
    leaf: String,
}
impl Trust {
    pub(super) fn load(target: &Target) -> Result<Self, Failure> {
        let pin = approved(target)?;
        let pem = std::env::var("TAOMNI_ORCH_PANWEI_CA_PEM").map_err(|_| Failure::Permissions)?;
        let der = trust_anchor(&pem, &pin.root_sha256)?;
        let cert = native_tls::Certificate::from_der(&der).map_err(|_| Failure::Permissions)?;
        if cert.to_der().map_err(|_| Failure::Permissions)? != der
            || hex::encode(Sha256::digest(&der)) == pin.certificate_sha256
        {
            return Err(Failure::Permissions);
        }
        let tls = native_tls::TlsConnector::builder()
            .disable_built_in_roots(true)
            .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
            .add_root_certificate(cert)
            .build()
            .map_err(|_| Failure::Failed)?;
        Ok(Self {
            tls: tls.into(),
            hostname: target.host.clone(),
            leaf: pin.certificate_sha256.clone(),
        })
    }

    pub(super) fn login(&self, review: &Arc<Review>) -> Connector {
        Connector(self.clone(), Some(review.clone()))
    }
    pub(super) fn cancellation(&self) -> Connector {
        Connector(self.clone(), None)
    }
}

pub(super) struct Connector(Trust, Option<Arc<Review>>);
pub(super) struct Stream(tokio_native_tls::TlsStream<TcpStream>);
fn rejected() -> io::Error {
    io::Error::other("PanWeiDB endpoint not approved")
}

impl TlsConnect<TcpStream> for Connector {
    type Stream = Stream;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Stream>> + Send>>;
    fn connect(self, stream: TcpStream) -> Self::Future {
        Box::pin(async move {
            let Self(trust, review) = self;
            let tls = trust
                .tls
                .connect(&trust.hostname, stream)
                .await
                .map_err(|_| rejected())?;
            let der = tls
                .get_ref()
                .peer_certificate()
                .map_err(|_| rejected())?
                .ok_or_else(rejected)?
                .to_der()
                .map_err(|_| rejected())?;
            if hex::encode(Sha256::digest(&der)) != trust.leaf {
                return Err(rejected());
            }
            // No startup parameters or credentials are written before this point.
            if let Some(review) = review {
                transport::current(&review).map_err(|_| rejected())?;
            }
            Ok(Stream(tls))
        })
    }
}

impl TlsStream for Stream {
    fn channel_binding(&self) -> ChannelBinding {
        self.0
            .get_ref()
            .tls_server_end_point()
            .ok()
            .flatten()
            .map_or_else(ChannelBinding::none, ChannelBinding::tls_server_end_point)
    }
}
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1076_ca_is_one_bounded_canonical_object_and_matches_exact_pem_digest() {
        let digest = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
        let pem = "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n";
        assert_eq!(trust_anchor(pem, &digest(pem)).unwrap(), [1, 2, 3]);
        assert!(trust_anchor(pem, &digest(pem.trim())).is_err());
        for invalid in [
            format!("{pem}{pem}"),
            format!("x{pem}"),
            format!("{pem} "),
            pem.replace("AQID", ""),
            pem.replace("AQID", "AQID!"),
            pem.replace("AQID", &"A".repeat(32768)),
            pem.replace("CERTIFICATE", "PRIVATE KEY"),
        ] {
            assert!(trust_anchor(&invalid, &digest(&invalid)).is_err());
        }
    }
}
