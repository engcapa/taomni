use crate::{Kind, Packet, Result, Snapshot};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, OsRng, Payload, rand_core::RngCore},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

pub struct Key {
    pub id: Uuid,
    pub kind: Kind,
    secret: Zeroizing<[u8; 32]>,
}

impl Key {
    pub fn generate(kind: Kind) -> Result<Zeroizing<String>> {
        let mut bytes = Zeroizing::new([0u8; 37]);
        bytes[0] = kind.tag();
        OsRng
            .try_fill_bytes(&mut bytes[1..33])
            .map_err(|_| "LOCAL_IO")?;
        let digest = Sha256::digest(&bytes[..33]);
        bytes[33..].copy_from_slice(&digest[..4]);
        Ok(Zeroizing::new(format!("TS1-{}", B64.encode(&bytes[..]))))
    }

    pub fn parse(kind: Kind, code: &str) -> Result<Self> {
        let encoded = code
            .trim()
            .strip_prefix("TS1-")
            .filter(|s| s.len() == 50)
            .ok_or("INVALID")?;
        let bytes = Zeroizing::new(B64.decode(encoded).map_err(|_| "INVALID")?);
        if bytes.len() != 37
            || bytes[0] != kind.tag()
            || Sha256::digest(&bytes[..33])[..4] != bytes[33..]
        {
            return Err("INVALID".into());
        }
        let mut key = Self {
            id: Uuid::nil(),
            kind,
            secret: Zeroizing::new(bytes[1..33].try_into().map_err(|_| "INVALID")?),
        };
        let mut id = [0; 16];
        key.derive(b"namespace", &mut id)?;
        key.id = Uuid::from_bytes(id);
        Ok(key)
    }

    fn derive(&self, label: &[u8], out: &mut [u8]) -> Result<()> {
        Hkdf::<Sha256>::new(Some(b"taomni-sync-v1"), self.secret.as_ref())
            .expand_multi_info(&[&[self.kind.tag()], label], out)
            .map_err(|_| "INTEGRITY".into())
    }

    /// Stable inside this dataset only. Never copy a device's vault fingerprint.
    pub fn identity(&self, domain: &[u8], bytes: &[u8]) -> Result<String> {
        let mut key = Zeroizing::new([0; 32]);
        self.derive(domain, key.as_mut())?;
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key.as_ref())
            .map_err(|_| "INTEGRITY")?;
        mac.update(bytes);
        Ok(B64.encode(mac.finalize().into_bytes()))
    }

    fn cipher(&self, op: Uuid) -> Result<Aes256Gcm> {
        let mut key = Zeroizing::new([0; 32]);
        self.derive(op.as_bytes(), key.as_mut())?;
        Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| "INTEGRITY".into())
    }

    fn seal(&self, op: Uuid, clear: &[u8]) -> Result<String> {
        let mut nonce = [0; 12];
        OsRng.try_fill_bytes(&mut nonce).map_err(|_| "LOCAL_IO")?;
        let mut packet = nonce.to_vec();
        packet.extend(
            self.cipher(op)?
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload {
                        msg: clear,
                        aad: self.id.as_bytes(),
                    },
                )
                .map_err(|_| "INTEGRITY")?,
        );
        let data = B64.encode(packet);
        if data.len() > self.kind.limit() {
            return Err("LIMIT".into());
        }
        Ok(data)
    }

    pub(crate) fn pack(&self, snap: &Snapshot) -> Result<Packet> {
        let clear = Zeroizing::new(serde_json::to_vec(snap).map_err(|_| "INTEGRITY")?);
        Ok(Packet {
            op: snap.op,
            data: self.seal(snap.op, &clear)?,
        })
    }

    pub(crate) fn unpack(&self, packet: &Packet) -> Result<Snapshot> {
        if packet.data.len() > self.kind.limit() {
            return Err("LIMIT".into());
        }
        let data = B64.decode(&packet.data).map_err(|_| "INTEGRITY")?;
        if data.len() < 28 {
            return Err("INTEGRITY".into());
        }
        let clear = Zeroizing::new(
            self.cipher(packet.op)?
                .decrypt(
                    Nonce::from_slice(&data[..12]),
                    Payload {
                        msg: &data[12..],
                        aad: self.id.as_bytes(),
                    },
                )
                .map_err(|_| "INTEGRITY")?,
        );
        let snap: Snapshot = serde_json::from_slice(&clear).map_err(|_| "INTEGRITY")?;
        snap.check(packet.op)?;
        Ok(snap)
    }
}
