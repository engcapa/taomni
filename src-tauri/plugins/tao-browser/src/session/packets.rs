//! Validate surface ordering before forwarding either direction. The CEF
//! policy callbacks still authorize each resource, including redirects.
use super::invalid;
use crate::profile::page_web as web;
use serde::Deserialize;
use std::io;

#[derive(Default)]
pub(super) struct Packets {
    #[cfg(any(windows, test))]
    tool_window: Option<(u32, u32, u64, std::time::Instant)>,
    sent: u32,
    tools: super::tools::Tools,
    media: super::media::Requests,
    dialogs: super::dialogs::Dialogs,
    received: u32,
    viewport: u32,
    source: u32,
    dimensions: Option<(u32, u32)>,
    last_frame: u32,
    pending: Option<u32>,
    menu_token: u32,
    focused: bool,
    ended: bool,
}

#[derive(Deserialize)]
struct Command {
    sequence: u32,
    viewport: u32,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    PageTool(super::tools::Command),
    MediaDecision(super::media::Answer),
    DialogDecision(super::dialogs::Answer),
    SourceControl(super::tools::SourceControl),
    Visibility {
        #[serde(default)]
        source: u32,
        visible: bool,
        width: u32,
        height: u32,
    },
    Ack {
        frame: u32,
    },
    Close {
        force: bool,
    },
    Navigate {
        revision: u64,
        address: String,
    },
    Focus {
        focused: bool,
    },
    Key {
        #[serde(rename = "keyCode")]
        key_code: u8,
        modifiers: u8,
        #[serde(rename = "code")]
        _code: String,
        #[serde(rename = "down")]
        _down: bool,
    },
    Ime {
        text: String,
        #[serde(rename = "commit")]
        _commit: bool,
    },
    Pointer {
        action: String,
        x: u32,
        y: u32,
        button: u8,
        #[serde(default)]
        buttons: u8,
        #[serde(default)]
        modifiers: u8,
        #[serde(default)]
        clicks: Option<u8>,
    },
    MenuAction {
        token: u32,
        document: u32,
        action: String,
    },
    Wheel {
        x: u32,
        y: u32,
        dx: i32,
        dy: i32,
        #[serde(default)]
        buttons: u8,
        #[serde(default)]
        modifiers: u8,
    },
    Command {
        action: String,
        text: Option<String>,
    },
}

const LIMIT: u32 = i32::MAX as u32;

impl Packets {
    #[cfg(any(windows, test))]
    pub(super) fn take_tool_window(&mut self, document: u32, request: u32) -> Option<u64> {
        let (issued, serial, window, received) = self.tool_window?;
        if self.ended
            || self.source != 0
            || self.dimensions.is_none()
            || !self.tools.owns_document(document)
            || (document, request) != (issued, serial)
            || received.elapsed() > std::time::Duration::from_secs(2)
        {
            return None;
        }
        self.tool_window = None;
        Some(window)
    }

    pub(super) fn sent(&self) -> u32 {
        self.sent
    }

    pub(super) fn command(&mut self, bytes: &[u8], revision: u64) -> io::Result<bool> {
        let message: Command = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if self.ended || self.sent >= LIMIT || message.sequence != self.sent + 1 {
            return Err(invalid());
        }
        let detached = matches!(&message.action, Action::Close { force: true });
        #[cfg(any(windows, test))]
        if matches!(
            &message.action,
            Action::Visibility { .. }
                | Action::Close { .. }
                | Action::PageTool(_)
                | Action::Navigate { .. }
                | Action::Command { .. }
        ) {
            self.tool_window = None;
        }
        match message.action {
            Action::Visibility {
                source,
                visible,
                width,
                height,
            } => {
                if (source != 0 && (!visible || !self.tools.source_view(source)))
                    || self.viewport >= LIMIT
                    || message.viewport != self.viewport + 1
                    || !(1..=4096).contains(&width)
                    || !(1..=4096).contains(&height)
                {
                    return Err(invalid());
                }
                self.focused &= visible && source == self.source;
                self.source = source;
                self.dimensions = visible.then_some((width, height));
                self.viewport = message.viewport;
            }
            Action::PageTool(tool) if message.viewport > 0 && message.viewport <= self.viewport => {
                self.tools.command(tool, self.last_frame)?;
            }
            _ if message.viewport != self.viewport => return Err(invalid()),
            Action::SourceControl(command) => self.tools.source_command(command, self.source)?,
            Action::DialogDecision(answer) => {
                self.dialogs
                    .answer(answer, self.source == 0 && self.dimensions.is_some())?;
            }
            Action::MediaDecision(answer) => {
                self.media
                    .command(answer, self.source == 0 && self.dimensions.is_some())?;
            }
            Action::Ack { frame } if self.pending == Some(frame) => self.pending = None,
            Action::Close { .. } => {}
            _ if self.dimensions.is_none() => return Err(invalid()),
            Action::Navigate {
                revision: current,
                address,
            } if self.source == 0 && revision <= u64::from(LIMIT) && current == revision => {
                web(&address).map_err(|_| invalid())?;
            }
            Action::Focus { focused } => self.focused = focused,
            Action::Key {
                key_code,
                modifiers,
                ..
            } if self.focused && key_code != 0 && modifiers <= 15 => {}
            Action::Ime { text, .. } if self.focused && text.encode_utf16().count() <= 8192 => {}
            Action::MenuAction {
                token,
                document,
                action,
            } if self.source == 0
                && token > 0
                && token <= self.menu_token
                && document > 0
                && document <= LIMIT
                && matches!(
                    action.as_str(),
                    "openLink" | "copy" | "cut" | "paste" | "selectAll"
                ) => {}
            Action::Pointer {
                action,
                x,
                y,
                button,
                buttons,
                modifiers,
                clicks,
            } if self.inside(x, y)
                && buttons <= 7
                && modifiers <= 15
                && clicks.is_none_or(|n| {
                    if action == "move" {
                        n == 0
                    } else {
                        (1..=3).contains(&n)
                    }
                })
                && button <= 2
                && matches!(action.as_str(), "down" | "up" | "move") => {}
            Action::Wheel {
                x,
                y,
                dx,
                dy,
                buttons,
                modifiers,
            } if self.inside(x, y)
                && buttons <= 7
                && modifiers <= 15
                && dx.unsigned_abs() <= 65536
                && dy.unsigned_abs() <= 65536 => {}
            Action::Command { action, text } => match (action.as_str(), text) {
                (
                    "back" | "forward" | "reload" | "stop" | "zoomIn" | "zoomOut" | "zoomReset",
                    None,
                ) if self.source == 0 => {}
                ("endFind", None) => {}
                ("find" | "findPrevious", Some(query))
                    if !query.is_empty() && query.encode_utf16().count() <= 1024 => {}
                _ => return Err(invalid()),
            },
            _ => return Err(invalid()),
        }
        self.sent = message.sequence;
        Ok(detached)
    }

    pub(super) fn disconnect(&self) -> io::Result<Vec<u8>> {
        if self.ended || self.sent >= LIMIT {
            return Err(invalid());
        }
        Ok(serde_json::to_vec(&serde_json::json!({
            "kind":"close", "sequence":self.sent + 1, "viewport":self.viewport, "force":true
        }))?)
    }

    fn inside(&self, x: u32, y: u32) -> bool {
        self.dimensions
            .is_some_and(|(width, height)| x < width && y < height)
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
        #[cfg(any(windows, test))]
        if matches!(bytes[3], 3 | 6 | 7 | 12) {
            self.tool_window = None;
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
            16 if viewport != 0
                && self.tools.owns_document(height)
                && frame == self.menu_token + 1
                && frame <= LIMIT
                && width & !0x5c == 0
                && (4..=8196).contains(&payload.len()) =>
            {
                let x = u16::from_le_bytes([payload[0], payload[1]]);
                let y = u16::from_le_bytes([payload[2], payload[3]]);
                if x >= 4096 || y >= 4096 {
                    return Err(invalid());
                }
                if payload.len() > 4 {
                    let address = std::str::from_utf8(&payload[4..]).map_err(|_| invalid())?;
                    web(address).map_err(|_| invalid())?;
                }
                self.menu_token = frame;
            }
            13 if viewport != 0 && (height == 0 || self.tools.owns_document(height)) => {
                self.dialogs.event(frame, height, width, payload)?;
            }
            14 if viewport != 0
                && frame == 0
                && width == 0
                && self.tools.owns_document(height)
                && payload.len() <= 8192 =>
            {
                let address = std::str::from_utf8(payload).map_err(|_| invalid())?;
                crate::profile::web(address).map_err(|_| invalid())?;
            }
            11 if viewport != 0
                && frame == 0
                && width <= 32
                && self.tools.owns_document(height)
                && payload.is_empty() => {}
            10 if viewport != 0
                && frame == 0
                && width <= 1
                && self.tools.owns_document(height)
                && payload.len() <= 8192 =>
            {
                let href = std::str::from_utf8(payload).map_err(|_| invalid())?;
                if href.is_empty() || href.chars().any(char::is_control) || web(href).is_err() {
                    return Err(invalid());
                }
            }
            6 if payload.is_empty() => self.tools.negotiate(width, height, frame)?,
            7 if payload.is_empty() => self.tools.receipt(width, height, frame)?,
            #[cfg(any(windows, test))]
            7 if width == 2 && payload.len() == 8 => {
                let window = u64::from_le_bytes(payload.try_into().map_err(|_| invalid())?);
                if window == 0 || window > u32::MAX as u64 {
                    return Err(invalid());
                }
                self.tools.receipt(width, height, frame)?;
                if viewport == self.viewport && self.dimensions.is_some() && self.source == 0 {
                    self.tool_window = Some((height, frame, window, std::time::Instant::now()));
                }
            }
            8 if self.tools.devices(height) => self.media.issue(height, frame, width, payload)?,
            9 if payload.is_empty() => self.media.outcome(frame, height, width)?,
            5 if frame == 0 && height == 0 && width <= 3 && payload.is_empty() => {}
            3 | 4 | 12 if frame == 0 && height == 0 && width == 0 && payload.is_empty() => {
                self.ended = bytes[3] != 4;
            }
            _ => return Err(invalid()),
        }
        self.received = seq;
        Ok(())
    }
}
