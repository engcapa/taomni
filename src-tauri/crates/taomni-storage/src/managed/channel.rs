//! Noise §7.4 single-message patterns with fresh ephemeral keys generated
//! by snow for EVERY message. The request uses X, responses and receipts
//! use independent K handshakes. The verification string is taken from the
//! completed request handshake (§11.2), never from an unauthenticated label.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use snow::Builder;
const REQUEST: &str = "Noise_X_25519_AESGCM_SHA256";
const DIRECT: &str = "Noise_K_25519_AESGCM_SHA256";
pub const WINDOW: i64 = 600_000;
fn mismatch<E>(_: E) -> String {
    "PAIR_MISMATCH".into()
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct DeviceKey {
    pub public: String,
    private: String,
}
impl Drop for DeviceKey {
    fn drop(&mut self) {
        self.private.zeroize();
    }
}
impl DeviceKey {
    pub fn generate() -> Result<Self> {
        let mut pair = Builder::new(REQUEST.parse().map_err(invalid)?)
            .generate_keypair()
            .map_err(invalid)?;
        let private = hex::encode(&pair.private);
        pair.private.zeroize();
        Ok(Self {
            public: hex::encode(pair.public),
            private,
        })
    }
    pub fn send(&self, route: &Route, peer: &str, message: &Message) -> Result<(Frame, String)> {
        let pattern = if route.kind == "request" {
            REQUEST
        } else {
            DIRECT
        };
        let prologue = encode(route)?;
        let private = Zeroizing::new(hex::decode(&self.private).map_err(invalid)?);
        let remote = hex::decode(peer).map_err(mismatch)?;
        let mut state = Builder::new(pattern.parse().map_err(invalid)?)
            .prologue(&prologue)
            .map_err(invalid)?
            .local_private_key(&private)
            .map_err(invalid)?
            .remote_public_key(&remote)
            .map_err(mismatch)?
            .build_initiator()
            .map_err(mismatch)?;
        let payload = Zeroizing::new(encode(message)?);
        if payload.len() > 4096 {
            return Err("LIMIT_EXCEEDED".into());
        }
        let mut bytes = vec![0u8; 8192];
        let n = state
            .write_message(&payload, &mut bytes)
            .map_err(mismatch)?;
        if !state.is_handshake_finished() {
            return Err("PAIR_MISMATCH".into());
        }
        Ok((
            Frame {
                route: route.clone(),
                body: B64.encode(&bytes[..n]),
            },
            check(state.get_handshake_hash()),
        ))
    }
    pub fn read(
        &self,
        frame: &Frame,
        expected: &Route,
        peer: Option<&str>,
    ) -> Result<(Message, String, String)> {
        if &frame.route != expected
            || peer.is_none() != (expected.kind == "request")
            || frame.body.len() > 12000
        {
            return Err("PAIR_MISMATCH".into());
        }
        let pattern = if peer.is_none() { REQUEST } else { DIRECT };
        let prologue = encode(expected)?;
        let private = Zeroizing::new(hex::decode(&self.private).map_err(invalid)?);
        let builder = Builder::new(pattern.parse().map_err(invalid)?)
            .prologue(&prologue)
            .map_err(invalid)?
            .local_private_key(&private)
            .map_err(invalid)?;
        let remote = peer.map(hex::decode).transpose().map_err(mismatch)?;
        let mut state = match &remote {
            Some(key) => builder.remote_public_key(key).map_err(mismatch)?,
            None => builder,
        }
        .build_responder()
        .map_err(mismatch)?;
        let bytes = B64.decode(&frame.body).map_err(mismatch)?;
        let mut payload = Zeroizing::new(vec![0; 8192]);
        let n = state.read_message(&bytes, &mut payload).map_err(mismatch)?;
        if !state.is_handshake_finished() {
            return Err("PAIR_MISMATCH".into());
        }
        let sender = hex::encode(state.get_remote_static().ok_or("PAIR_MISMATCH")?);
        let message = serde_json::from_slice(&payload[..n]).map_err(mismatch)?;
        Ok((message, check(state.get_handshake_hash()), sender))
    }
}

fn check(hash: &[u8]) -> String {
    hash[..16]
        .as_chunks::<2>()
        .0
        .iter()
        .map(hex::encode_upper)
        .collect::<Vec<_>>()
        .join("-")
}
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub context: String,
    pub generation: u64,
    pub request: Uuid,
    pub receiver: Uuid,
    pub sender: Uuid,
    pub created: i64,
    pub expires: i64,
    pub kind: String,
}
impl Route {
    pub fn validate(&self, context: &str, generation: u64, now: i64) -> Result<()> {
        if self.context != context
            || self.generation != generation
            || self.request.is_nil()
            || self.sender.is_nil()
            || self.receiver.is_nil()
            || self.sender == self.receiver
            || self.created.checked_add(WINDOW) != Some(self.expires)
            || self.created > now.saturating_add(30_000)
        {
            return Err("PAIR_MISMATCH".into());
        }
        if self.expires <= now {
            return Err("PAIR_EXPIRED".into());
        }
        Ok(())
    }
    pub fn next(&self, kind: &str, reverse: bool) -> Self {
        let mut out = self.clone();
        if reverse {
            std::mem::swap(&mut out.sender, &mut out.receiver);
        }
        out.kind = kind.into();
        out
    }
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub route: Route,
    pub body: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub device: Device,
    pub check: String,
    pub state: String,
    pub credential: Option<String>,
}
impl Drop for Message {
    fn drop(&mut self) {
        self.credential.zeroize();
    }
}
