//! The tool target is always the enclosing session binding. There is no
//! field for a process, URL, frame, arbitrary CDP method or script.
use super::invalid;
use serde::Deserialize;
use std::{collections::BTreeMap, io};

pub(super) const DEVTOOLS: u32 = 1;
pub(super) const SOURCE: u32 = 2;
const LIMIT: u32 = i32::MAX as u32;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Command {
    ShowDevTools {
        request: u32,
        document: u32,
    },
    ToggleDevTools {
        request: u32,
        document: u32,
    },
    CloseDevTools {
        request: u32,
        document: u32,
    },
    InspectElement {
        request: u32,
        document: u32,
        x: u32,
        y: u32,
        frame: u32,
    },
    ViewSource {
        request: u32,
        document: u32,
    },
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum SourceControl {
    Close { document: u32 },
    Copy { document: u32 },
    SelectAll { document: u32 },
    Original(Style),
    Snapshot(Style),
    Wrap(Style),
    Unwrap(Style),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Style {
    request: u32,
    document: u32,
    #[serde(rename = "dark")]
    _dark: bool,
}

#[derive(Default)]
pub(super) struct Tools {
    flags: u32,
    protocol: u32,
    document: u32,
    last: u32,
    source: u32,
    pending: BTreeMap<u32, (u32, u32)>,
}

impl Tools {
    pub(super) fn owns_document(&self, document: u32) -> bool {
        self.flags != 0 && document != 0 && self.document == document
    }

    pub(super) fn devices(&self, document: u32) -> bool {
        self.flags & 4 != 0 && document != 0 && self.document == document
    }

    pub fn negotiate(&mut self, flags: u32, version: u32, document: u32) -> io::Result<()> {
        if !matches!(version, 1 | 0x101 | 0x201)
            || self.protocol != 0 && self.protocol != version
            || flags == 0
            || flags > 15
            || document > LIMIT
            || (self.flags != 0 && self.flags != flags)
            || (document != 0 && (document < self.document || document > self.document + 1))
        {
            return Err(invalid());
        }
        self.protocol = version;
        self.flags = flags;
        self.document = self.document.max(document);
        Ok(())
    }

    pub fn command(&mut self, command: Command, frame_seen: u32) -> io::Result<()> {
        let (request, document, capability) = match command {
            Command::InspectElement {
                request,
                document,
                x,
                y,
                frame,
            } => {
                if frame == 0 || frame > frame_seen || x >= 4096 || y >= 4096 {
                    return Err(invalid());
                }
                (request, document, DEVTOOLS)
            }
            Command::ShowDevTools { request, document }
            | Command::ToggleDevTools { request, document }
            | Command::CloseDevTools { request, document } => (request, document, DEVTOOLS),
            Command::ViewSource { request, document } => (request, document, SOURCE),
        };
        self.register(request, document, capability)?;
        if capability == SOURCE {
            self.source = document;
        }
        Ok(())
    }

    pub fn register(&mut self, request: u32, document: u32, capability: u32) -> io::Result<()> {
        if self.flags & capability == 0
            || request != self.last + 1
            || request > LIMIT
            || document == 0
            || document > self.document
            || self.pending.len() >= 16
        {
            return Err(invalid());
        }
        self.last = request;
        self.pending.insert(request, (document, capability));
        Ok(())
    }

    pub fn source_view(&self, document: u32) -> bool {
        document > 0 && document == self.source && self.flags & SOURCE != 0
    }

    pub fn source_command(&mut self, command: SourceControl, visible: u32) -> io::Result<()> {
        match command {
            SourceControl::Close { document } if self.source_view(document) => {
                self.source = 0;
                Ok(())
            }
            SourceControl::Copy { document } | SourceControl::SelectAll { document }
                if self.source_view(document) && visible == document =>
            {
                Ok(())
            }
            SourceControl::Original(style)
            | SourceControl::Snapshot(style)
            | SourceControl::Wrap(style)
            | SourceControl::Unwrap(style)
                if self.source_view(style.document) && visible == style.document =>
            {
                self.register(style.request, style.document, SOURCE)
            }
            _ => Err(invalid()),
        }
    }

    // The CEF UI thread checks the live viewport, document and last paint.
    // A delayed but well-formed intent gets a per-request rejection rather
    // than invalidating every page in this engine.
    pub fn receipt(&mut self, state: u32, document: u32, request: u32) -> io::Result<()> {
        if document == 0 || document > self.document || !(1..=20).contains(&state) {
            return Err(invalid());
        }
        if request == 0 {
            return match state {
                4 if self.flags & DEVTOOLS != 0 => Ok(()),
                19 if self.flags & SOURCE != 0 => Ok(()),
                _ => Err(invalid()),
            };
        }
        let &(issued, required) = self.pending.get(&request).ok_or_else(invalid)?;
        if issued != document
            || !matches!((required, state),
            (DEVTOOLS, 1..=8) | (SOURCE, 5..=7 | 9..=20))
        {
            return Err(invalid());
        }
        if !matches!(state, 1 | 3 | 9) {
            self.pending.remove(&request);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::packets::Packets;
    use serde_json::json;

    fn packet(kind: u8, seq: u32, code: u32, document: u32, request: u32) -> Vec<u8> {
        let mut bytes = vec![b'T', b'B', 1, kind];
        for value in [seq, 1, code, document, request, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    fn visible() -> Packets {
        let mut packets = Packets::default();
        packets.command(br#"{"kind":"visibility","viewport":1,"sequence":1,"visible":true,"width":10,"height":5}"#,0).unwrap();
        packets
    }

    #[test]
    fn cursor_is_fixed_width_and_bound_to_a_negotiated_document() {
        let mut stream = visible();
        assert!(stream.event(&packet(11, 1, 1, 1, 0)).is_err());
        stream.event(&packet(6, 1, 3, 0x201, 1)).unwrap();
        for (shape, document, frame) in [(33, 1, 0), (1, 2, 0), (1, 1, 1)] {
            assert!(
                stream
                    .event(&packet(11, 2, shape, document, frame))
                    .is_err()
            );
        }
        let mut extended = packet(11, 2, 1, 1, 0);
        extended.push(0);
        assert!(stream.event(&extended).is_err());
        stream.event(&packet(11, 2, 1, 1, 0)).unwrap();
        stream.event(&packet(11, 3, 0, 1, 0)).unwrap();
    }

    #[test]
    fn new_tab_is_a_bounded_proposal_on_the_negotiated_document_only() {
        let mut stream = visible();
        stream.event(&packet(6, 1, 3, 0x201, 1)).unwrap();
        for (disposition, document, url) in [
            (0, 0, "https://example.org/"),
            (1, 2, "https://example.org/"),
            (2, 1, "https://example.org/"),
            (0, 1, "javascript:alert(0)"),
            (0, 1, "file:///some-file"),
            (0, 1, "https://user@example.org/"),
            (0, 1, "https://example.org/\n"),
        ] {
            let mut value = packet(10, 2, disposition, document, 0);
            value.extend_from_slice(url.as_bytes());
            assert!(stream.event(&value).is_err());
        }
        for disposition in 0..=1 {
            let mut value = packet(10, 2 + disposition, disposition, 1, 0);
            value.extend_from_slice(b"https://example.org/path?q=open#link");
            stream.event(&value).unwrap();
        }
    }

    #[test]
    fn unsupported_actions_and_payload_extensions_fail_closed() {
        let command = json!({"kind":"pageTool","sequence":2,"viewport":1,"action":"showDevTools",
                             "request":1,"document":1});
        let mut legacy = visible();
        assert!(legacy.command(command.to_string().as_bytes(), 0).is_err());
        let mut packets = visible();
        packets.event(&packet(6, 1, DEVTOOLS, 1, 1)).unwrap();
        for key in [
            "url",
            "text",
            "path",
            "method",
            "script",
            "frame",
            "target",
            "owner",
            "x",
            "noSandbox",
        ] {
            let mut bad = command.clone();
            bad[key] = "invalid".into();
            assert!(
                packets.command(bad.to_string().as_bytes(), 0).is_err(),
                "{key}"
            );
        }
        for action in ["execute", "viewSource", "inspectElement", "inspect", ""] {
            let mut bad = command.clone();
            bad["action"] = action.into();
            assert!(packets.command(bad.to_string().as_bytes(), 0).is_err());
        }
        packets.command(command.to_string().as_bytes(), 0).unwrap();
        packets.event(&packet(7, 2, 1, 1, 1)).unwrap();
        packets.event(&packet(7, 3, 2, 1, 1)).unwrap();
        assert!(packets.event(&packet(7, 4, 2, 1, 1)).is_err());
        packets.event(&packet(7, 4, 4, 1, 0)).unwrap();
    }

    #[test]
    fn a_valid_stale_request_receives_a_failure_without_stopping_the_session() {
        let mut packets = visible();
        packets.event(&packet(6, 1, DEVTOOLS, 1, 1)).unwrap();
        packets.event(&packet(6, 2, DEVTOOLS, 1, 2)).unwrap();
        let command = br#"{"kind":"pageTool","action":"toggleDevTools","document":1,"request":1,"sequence":2,"viewport":1}"#;
        packets.command(command, 0).unwrap();
        packets.event(&packet(7, 3, 6, 1, 1)).unwrap();
        packets
            .command(
                br#"{"kind":"command","sequence":3,"viewport":1,"action":"reload"}"#,
                0,
            )
            .unwrap();
        assert!(packets.command(command, 0).is_err());
        let mut injected = packet(7, 4, 4, 2, 0);
        injected.push(0);
        assert!(packets.event(&injected).is_err());
    }

    #[test]
    fn source_controls_require_an_existing_view_and_never_accept_content() {
        let mut packets = visible();
        packets.event(&packet(6, 1, SOURCE, 1, 1)).unwrap();
        let view = |sequence| {
            json!({"kind":"visibility","sequence":sequence,"viewport":2,
            "source":1,"visible":true,"width":10,"height":5})
            .to_string()
        };
        assert!(packets.command(view(2).as_bytes(), 0).is_err());
        let open = json!({"kind":"pageTool","action":"viewSource","document":1,
            "request":1,"sequence":2,"viewport":1});
        packets.command(open.to_string().as_bytes(), 0).unwrap();
        packets.event(&packet(7, 2, 9, 1, 1)).unwrap();
        packets.event(&packet(7, 3, 12, 1, 1)).unwrap();
        packets.command(view(3).as_bytes(), 0).unwrap();
        let mut command = json!({"kind":"sourceControl","action":"snapshot",
            "document":1,"request":2,"dark":true,"sequence":4,"viewport":2});
        for key in [
            "url", "text", "filename", "source", "script", "frame", "owner",
        ] {
            let mut bad = command.clone();
            bad[key] = "injected".into();
            assert!(packets.command(bad.to_string().as_bytes(), 0).is_err());
        }
        packets.command(command.to_string().as_bytes(), 0).unwrap();
        packets.event(&packet(7, 4, 11, 1, 2)).unwrap();
        command =
            json!({"kind":"sourceControl","action":"copy","sequence":5,"document":2,"viewport":2});
        assert!(packets.command(command.to_string().as_bytes(), 0).is_err());
        command["document"] = 1.into();
        packets.command(command.to_string().as_bytes(), 0).unwrap();
        command["sequence"] = 6.into();
        command["action"] = "close".into();
        packets.command(command.to_string().as_bytes(), 0).unwrap();
        command["sequence"] = 7.into();
        command["action"] = "copy".into();
        assert!(packets.command(command.to_string().as_bytes(), 0).is_err());
    }
}
