//! Validate surface ordering before forwarding either direction. The CEF
//! policy callbacks still authorize each resource, including redirects.
use super::invalid;
use crate::profile::web;
use serde::Deserialize;
use std::io;

#[derive(Default)]
pub(super) struct Packets {
    sent: u32,
    received: u32,
    viewport: u32,
    dimensions: Option<(u32, u32)>,
    last_frame: u32,
    pending: Option<u32>,
    ended: bool,
}

#[derive(Deserialize)]
struct Command<'a> {
    kind: &'a str,
    sequence: u32,
    viewport: u32,
    visible: Option<bool>,
    width: Option<u32>,
    height: Option<u32>,
    revision: Option<u64>,
    address: Option<String>,
    force: Option<bool>,
    frame: Option<u32>,
}

const LIMIT: u32 = i32::MAX as u32;

impl Packets {
    pub(super) fn command(&mut self, bytes: &[u8], revision: u64) -> io::Result<()> {
        let message: Command = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if self.ended || self.sent >= LIMIT || message.sequence != self.sent + 1 {
            return Err(invalid());
        }
        if message.kind == "visibility" {
            if self.viewport >= LIMIT || message.viewport != self.viewport + 1 {
                return Err(invalid());
            }
            let width = message.width.ok_or_else(invalid)?;
            let height = message.height.ok_or_else(invalid)?;
            if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
                return Err(invalid());
            }
            self.dimensions = message
                .visible
                .ok_or_else(invalid)?
                .then_some((width, height));
            self.viewport = message.viewport;
        } else {
            if message.viewport != self.viewport {
                return Err(invalid());
            }
            match message.kind {
                "ack" if message.frame.is_some() && message.frame == self.pending => {
                    self.pending = None
                }
                "close" if message.force.is_some() => {}
                _ if self.dimensions.is_none() => return Err(invalid()),
                "navigate"
                    if revision <= u64::from(LIMIT) && message.revision == Some(revision) =>
                {
                    web(message.address.as_deref().ok_or_else(invalid)?).map_err(|_| invalid())?;
                }
                "pointer" | "wheel" | "focus" | "ime" | "key" | "command" => {}
                _ => return Err(invalid()),
            }
        }
        self.sent = message.sequence;
        Ok(())
    }

    pub(super) fn event(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.ended || bytes.len() < 28 || !bytes.starts_with(b"TB\x01") {
            return Err(invalid());
        }
        let field =
            |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let seq = field(4);
        let viewport = field(8);
        let (width, height) = (field(12), field(16));
        let frame = field(20);
        let payload = &bytes[28..];
        if self.received.checked_add(1) != Some(seq) || viewport > self.viewport || field(24) != 0 {
            return Err(invalid());
        }
        match bytes[3] {
            1 => {
                // A late paint from an old viewport must still be acknowledged
                // by the renderer. It will never be displayed in the new view.
                if viewport == 0
                    || self.pending.is_some()
                    || frame <= self.last_frame
                    || frame > LIMIT
                    || !(1..=4096).contains(&width)
                    || !(1..=4096).contains(&height)
                    || payload.len() != (width * height * 4) as usize
                    || (viewport == self.viewport && self.dimensions != Some((width, height)))
                {
                    return Err(invalid());
                }
                self.pending = Some(frame);
                self.last_frame = frame;
            }
            2 if frame == 0 && height == 0 && width <= 7 && payload.len() <= 8192 => {
                if !payload.is_empty() {
                    let origin = std::str::from_utf8(payload).map_err(|_| invalid())?;
                    let canonical = web(origin)
                        .map_err(|_| invalid())?
                        .origin()
                        .ascii_serialization();
                    if origin != canonical && origin.strip_suffix('/') != Some(canonical.as_str()) {
                        return Err(invalid());
                    }
                }
            }
            3 | 4 if frame == 0 && height == 0 && width == 0 && payload.is_empty() => {
                self.ended = bytes[3] == 3;
            }
            _ => return Err(invalid()),
        }
        self.received = seq;
        Ok(())
    }
}
