//! Private-root TLS policy shared by independently authorized database readers.
use super::Failure;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

pub(super) fn trust_anchor(pem: &str, digest: &str) -> Result<Vec<u8>, Failure> {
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

pub(super) fn connector(
    pem: &str,
    root: &str,
    leaf: &str,
) -> Result<tokio_native_tls::TlsConnector, Failure> {
    let der = trust_anchor(pem, root)?;
    let cert = native_tls::Certificate::from_der(&der).map_err(|_| Failure::Permissions)?;
    if cert.to_der().map_err(|_| Failure::Permissions)? != der
        || hex::encode(Sha256::digest(&der)) == leaf
    {
        return Err(Failure::Permissions);
    }
    let tls = native_tls::TlsConnector::builder()
        .disable_built_in_roots(true)
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .add_root_certificate(cert)
        .build()
        .map_err(|_| Failure::Failed)?;
    Ok(tls.into())
}
