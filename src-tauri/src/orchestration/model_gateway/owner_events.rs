//! Framing for personal models. Only a complete, validated answer can
//! leave Core. Each provider owns its own chunk and termination rules.
use super::{
    Result,
    contract::{MAX_RESPONSE, Manifest},
    deepseek, denied, gemini,
    measurement::Reading,
};
use zeroize::{Zeroize, Zeroizing};

const MAX_LINE: usize = 512 * 1024;

enum Body {
    Gemini(gemini::Frames),
    DeepSeek(deepseek::Frames),
}

impl Body {
    fn complete(&self) -> bool {
        match self {
            Self::Gemini(events) => events.complete(),
            Self::DeepSeek(events) => events.complete(),
        }
    }

    fn accept(&mut self, frame: &[u8], manifest: &Manifest, key: &str) -> Result<()> {
        match self {
            Self::Gemini(events) => events.accept(frame, manifest, key),
            Self::DeepSeek(events) => events.accept(frame, manifest, key),
        }
    }

    fn finish(self) -> Result<(Zeroizing<String>, Reading)> {
        match self {
            Self::Gemini(events) => events.finish(),
            Self::DeepSeek(events) => events.finish(),
        }
    }
}

pub(super) struct EventStream<'a> {
    manifest: &'a Manifest,
    key: &'a str,
    line: Zeroizing<Vec<u8>>,
    pending: Option<Zeroizing<Vec<u8>>>,
    body: Body,
    received: u64,
    checked: u64,
    failed: bool,
}

impl<'a> EventStream<'a> {
    pub(super) fn new(manifest: &'a Manifest, key: &'a str) -> Result<Self> {
        if !manifest.owner_stream() || !manifest.accepts_key(key) {
            return Err(denied());
        }
        Ok(Self {
            manifest,
            key,
            line: Zeroizing::new(Vec::new()),
            pending: None,
            body: if manifest.deepseek_stream() {
                Body::DeepSeek(Default::default())
            } else {
                Body::Gemini(Default::default())
            },
            received: 0,
            checked: 0,
            failed: false,
        })
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<u64> {
        if self.failed || self.received.saturating_add(bytes.len() as u64) > MAX_RESPONSE {
            self.failed = true;
            return Err(denied());
        }
        self.failed = true;
        for &byte in bytes {
            self.received += 1;
            if byte == b'\n' {
                if self.line.last() == Some(&b'\r') {
                    self.line.pop();
                }
                self.end_line()?;
                self.line.zeroize();
            } else {
                if self.line.len() >= MAX_LINE || byte == 0 || self.line.last() == Some(&b'\r') {
                    return Err(denied());
                }
                self.line.push(byte);
            }
        }
        self.failed = false;
        Ok(self.checked)
    }

    fn end_line(&mut self) -> Result<()> {
        let line = std::str::from_utf8(&self.line).map_err(|_| denied())?;
        if line.is_empty() {
            if let Some(frame) = self.pending.take() {
                self.body.accept(&frame, self.manifest, self.key)?;
                self.checked = self.received;
            }
            return Ok(());
        }
        if self.body.complete() || line.contains(self.key) {
            return Err(denied());
        }
        if line.starts_with(':') {
            return Ok(());
        }
        let data = line.strip_prefix("data:").ok_or_else(denied)?;
        if self.pending.is_some() || data.trim().is_empty() {
            return Err(denied());
        }
        self.pending = Some(Zeroizing::new(data.as_bytes().to_vec()));
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(Zeroizing<String>, Reading)> {
        if self.failed || !self.line.is_empty() || self.pending.is_some() {
            return Err(denied());
        }
        self.body.finish()
    }
}
