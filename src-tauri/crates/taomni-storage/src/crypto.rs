//! Per-space secrets never appear in provider requests. The complete metadata
//! record is authenticated, including the content digest and original length.
use crate::{Context, Error, Fingerprint, Result};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, OsRng, Payload, rand_core::RngCore},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;
use zeroize::Zeroizing;

const BLOCK: usize = 1024 * 1024;
const MAGIC: &[u8; 4] = b"TFS1";

pub struct SpaceKey {
    pub(crate) id: Uuid,
    secret: Zeroizing<[u8; 32]>,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| Error::Local)?;
    Ok(bytes)
}

impl SpaceKey {
    pub fn generate() -> Result<Self> {
        Ok(Self {
            id: Uuid::new_v4(),
            secret: Zeroizing::new(random()?),
        })
    }
    pub fn namespace(&self) -> Uuid {
        self.id
    }
    pub fn recovery_code(&self) -> Zeroizing<String> {
        let mut bytes = Zeroizing::new(self.id.as_bytes().to_vec());
        bytes.extend_from_slice(self.secret.as_ref());
        let hash = Sha256::digest(&bytes);
        bytes.extend_from_slice(&hash[..4]);
        Zeroizing::new(URL_SAFE_NO_PAD.encode(&bytes))
    }
    pub fn parse(code: &str) -> Result<Self> {
        if code.trim().len() != 70 {
            return Err(Error::Invalid);
        }
        let decoded = Zeroizing::new(
            URL_SAFE_NO_PAD
                .decode(code.trim())
                .map_err(|_| Error::Invalid)?,
        );
        if decoded.len() != 52 || Sha256::digest(&decoded[..48])[..4] != decoded[48..] {
            return Err(Error::Invalid);
        }
        let id = Uuid::from_slice(&decoded[..16]).map_err(|_| Error::Invalid)?;
        Ok(Self {
            id,
            secret: Zeroizing::new(decoded[16..48].try_into().map_err(|_| Error::Invalid)?),
        })
    }

    fn cipher(&self, label: &[u8], salt: &[u8]) -> Result<Aes256Gcm> {
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(salt), self.secret.as_ref())
            .expand_multi_info(
                &[b"taomni-storage-v1", self.id.as_bytes(), label],
                key.as_mut(),
            )
            .map_err(|_| Error::Invalid)?;
        Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| Error::Invalid)
    }

    pub(crate) fn seal<T: Serialize>(&self, key: &str, value: &T) -> Result<Vec<u8>> {
        let clear = Zeroizing::new(serde_json::to_vec(value).map_err(|_| Error::Invalid)?);
        let nonce = random::<12>()?;
        let cipher = self.cipher(b"record", key.as_bytes())?;
        let encrypted = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &clear,
                    aad: key.as_bytes(),
                },
            )
            .map_err(|_| Error::Integrity)?;
        let mut result = MAGIC.to_vec();
        result.extend_from_slice(&nonce);
        result.extend(encrypted);
        Ok(result)
    }

    pub(crate) fn open<T: DeserializeOwned>(&self, key: &str, bytes: &[u8]) -> Result<T> {
        if bytes.len() < 32 || !bytes.starts_with(MAGIC) {
            return Err(Error::Format);
        }
        let cipher = self.cipher(b"record", key.as_bytes())?;
        let clear = Zeroizing::new(
            cipher
                .decrypt(
                    Nonce::from_slice(&bytes[4..16]),
                    Payload {
                        msg: &bytes[16..],
                        aad: key.as_bytes(),
                    },
                )
                .map_err(|_| Error::Integrity)?,
        );
        serde_json::from_slice(&clear).map_err(|_| Error::Format)
    }

    /// A fresh random salt gives each content snapshot an independent key.
    /// Index and original length prevent reordering and truncation. An empty
    /// encrypted file still has one authenticated block.
    pub(crate) async fn transform(
        &self,
        id: Uuid,
        source: &Path,
        to: &Path,
        mode: Transform,
        ctx: &Context,
    ) -> Result<Fingerprint> {
        let input = tokio::fs::File::open(source).await?;
        let len = input.metadata().await?.len();
        let mut output = tokio::fs::File::create(to).await?;
        let fp = self.stream(id, input, len, &mut output, mode, ctx).await?;
        output.sync_all().await?;
        Ok(fp)
    }

    pub(crate) async fn stream(
        &self,
        id: Uuid,
        mut input: impl tokio::io::AsyncRead + Unpin,
        len: u64,
        mut output: impl tokio::io::AsyncWrite + Unpin,
        mode: Transform,
        ctx: &Context,
    ) -> Result<Fingerprint> {
        let (length, codec) = match mode {
            Transform::Plain => (len, None),
            Transform::Encrypt => {
                let salt = random::<32>()?;
                output.write_all(MAGIC).await?;
                output.write_all(&salt).await?;
                (len, Some(self.cipher(b"payload", &salt)?))
            }
            Transform::Decrypt(length) => {
                let mut header = [0; 36];
                input
                    .read_exact(&mut header)
                    .await
                    .map_err(|_| Error::Integrity)?;
                if !header.starts_with(MAGIC) {
                    return Err(Error::Format);
                }
                (length, Some(self.cipher(b"payload", &header[4..])?))
            }
        };
        let mut hash = Sha256::new();
        let decrypt = matches!(mode, Transform::Decrypt(_));
        let mut done = 0;
        for index in 0..length.div_ceil(BLOCK as u64).max(1) {
            ctx.check()?;
            let count = (length - done).min(BLOCK as u64) as usize;
            let mut buffer = Zeroizing::new(vec![0; count + if decrypt { 16 } else { 0 }]);
            input
                .read_exact(&mut buffer)
                .await
                .map_err(|_| Error::Integrity)?;
            if let Some(cipher) = codec.as_ref() {
                let mut nonce = [0u8; 12];
                nonce[4..].copy_from_slice(&index.to_be_bytes());
                let mut aad = id.as_bytes().to_vec();
                aad.extend_from_slice(&length.to_be_bytes());
                let payload = Payload {
                    msg: &buffer,
                    aad: &aad,
                };
                let result = Zeroizing::new(
                    if decrypt {
                        cipher.decrypt(Nonce::from_slice(&nonce), payload)
                    } else {
                        cipher.encrypt(Nonce::from_slice(&nonce), payload)
                    }
                    .map_err(|_| Error::Integrity)?,
                );
                if decrypt {
                    hash.update(&result)
                } else {
                    hash.update(&buffer)
                }
                output.write_all(&result).await?;
            } else {
                hash.update(&buffer);
                output.write_all(&buffer).await?;
            }
            done += count as u64;
            ctx.report(
                if decrypt { "decrypting" } else { "preparing" },
                done,
                Some(length),
            );
        }
        if input.read(&mut [0u8; 1]).await? != 0 {
            return Err(Error::Integrity);
        }
        output.flush().await?;
        Ok(Fingerprint {
            length,
            sha256: hash.finalize().into(),
        })
    }
}

pub(crate) enum Transform {
    Plain,
    Encrypt,
    Decrypt(u64),
}
