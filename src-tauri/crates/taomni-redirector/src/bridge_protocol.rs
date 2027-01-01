//! Versioned local management protocol between Taomni and its macOS Redirector
//! bridge process. The transport is newline-delimited JSON over child stdio;
//! Redirector's own protobuf IPC remains isolated inside the bridge.

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;
pub const MAX_MANAGEMENT_LINE: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "camelCase")]
pub enum BridgeCommand {
    Apply {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
        actions: Vec<String>,
    },
    Ping {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
    },
    Stop {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum BridgeEvent {
    ControlReady {
        version: u32,
        provider_pid: u32,
    },
    Applied {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
    },
    Pong {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
    },
    Stopped {
        version: u32,
        request_id: u64,
        session_id: String,
        generation: u64,
        /// An unsolicited stop is terminal only after the inert frame was sent.
        /// Older v1 peers omit/ignore this optional diagnostic field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Error {
        version: u32,
        request_id: Option<u64>,
        message: String,
        /// Present when the bridge attempted but failed its terminal cleanup.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cleanup_error: Option<String>,
    },
}

impl BridgeCommand {
    pub fn version(&self) -> u32 {
        match self {
            Self::Apply { version, .. }
            | Self::Ping { version, .. }
            | Self::Stop { version, .. } => *version,
        }
    }
}

pub fn encode_line<T: Serialize>(value: &T) -> Result<String, String> {
    let mut encoded = serde_json::to_string(value).map_err(|error| error.to_string())?;
    if encoded.len() >= MAX_MANAGEMENT_LINE {
        return Err(format!(
            "Redirector bridge management message exceeds {MAX_MANAGEMENT_LINE} bytes"
        ));
    }
    encoded.push('\n');
    Ok(encoded)
}

/// Cancellation-safe, bounded newline framing for both sides of the child
/// stdio protocol. Bytes consumed before a pending read remain in the reader
/// (not the cancelled future), even when a flow/heartbeat wins `select!`.
pub struct ManagementReader<R> {
    reader: R,
    frame: Vec<u8>,
}

impl<R: AsyncBufRead + Unpin> ManagementReader<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            frame: Vec::new(),
        }
    }

    pub async fn next_line(&mut self) -> Result<Option<String>, String> {
        loop {
            let available = self
                .reader
                .fill_buf()
                .await
                .map_err(|error| error.to_string())?;
            if available.is_empty() {
                return if self.frame.is_empty() {
                    Ok(None)
                } else {
                    Err("unterminated Redirector management frame".into())
                };
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let size = newline.map_or(available.len(), |index| index + 1);
            if size > MAX_MANAGEMENT_LINE.saturating_sub(self.frame.len()) {
                return Err(format!(
                    "Redirector management frame exceeds {MAX_MANAGEMENT_LINE} bytes"
                ));
            }
            self.frame.extend_from_slice(&available[..size]);
            self.reader.consume(size);
            if newline.is_some() {
                let frame = std::mem::take(&mut self.frame);
                return String::from_utf8(frame).map(Some).map_err(|error| {
                    format!("invalid UTF-8 in Redirector management frame: {error}")
                });
            }
        }
    }
}

pub fn decode_line<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, String> {
    if line.len() > MAX_MANAGEMENT_LINE {
        return Err(format!(
            "Redirector bridge management message exceeds {MAX_MANAGEMENT_LINE} bytes"
        ));
    }
    serde_json::from_str(line.trim_end()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncWriteExt, BufReader, duplex};

    #[test]
    fn command_round_trip_is_versioned() {
        let command = BridgeCommand::Apply {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 42,
            session_id: "session-1".into(),
            generation: 1,
            actions: vec!["!/Applications/Taomni.app/".into()],
        };
        let line = encode_line(&command).unwrap();
        let decoded: BridgeCommand = decode_line(&line).unwrap();
        assert_eq!(decoded, command);
        assert_eq!(decoded.version(), BRIDGE_PROTOCOL_VERSION);
    }

    #[test]
    fn oversized_management_message_is_rejected() {
        let line = "x".repeat(MAX_MANAGEMENT_LINE + 1);
        assert!(decode_line::<BridgeCommand>(&line).is_err());
    }

    #[tokio::test]
    async fn partial_command_and_event_survive_repeated_select_cancellation() {
        let command = BridgeCommand::Ping {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 2,
            session_id: "会话".into(),
            generation: 1,
        };
        let event = BridgeEvent::Pong {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 2,
            session_id: "会话".into(),
            generation: 1,
        };
        let (mut writer, reader) = duplex(4096);
        let mut reader = ManagementReader::new(BufReader::with_capacity(7, reader));
        let bytes = encode_line(&command).unwrap().into_bytes();
        let split = bytes.iter().position(|b| !b.is_ascii()).unwrap() + 1;
        for part in [&bytes[..4], &bytes[4..split]] {
            writer.write_all(part).await.unwrap();
            tokio::select! {
                biased;
                result = reader.next_line() => panic!("partial frame completed: {result:?}"),
                _ = std::future::ready(()) => {},
            }
        }
        writer.write_all(&bytes[split..]).await.unwrap();
        writer
            .write_all(encode_line(&event).unwrap().as_bytes())
            .await
            .unwrap();
        assert_eq!(
            decode_line::<BridgeCommand>(&reader.next_line().await.unwrap().unwrap()).unwrap(),
            command
        );
        assert_eq!(
            decode_line::<BridgeEvent>(&reader.next_line().await.unwrap().unwrap()).unwrap(),
            event
        );
        writer.shutdown().await.unwrap();
        assert!(reader.next_line().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn bounded_framing_rejects_overlong_and_truncated_lines() {
        let (mut writer, reader) = duplex(MAX_MANAGEMENT_LINE + 1);
        let mut reader = ManagementReader::new(BufReader::new(reader));
        // Accumulate across separately cancelled reads; the second part cannot
        // reset the size budget for the original frame.
        writer
            .write_all(&vec![b'x'; MAX_MANAGEMENT_LINE])
            .await
            .unwrap();
        tokio::select! {
            biased;
            result = reader.next_line() => panic!("partial frame completed: {result:?}"),
            _ = std::future::ready(()) => {},
        }
        writer.write_all(b"\n").await.unwrap();
        assert!(reader.next_line().await.unwrap_err().contains("exceeds"));

        let (mut writer, reader) = duplex(32);
        let mut reader = ManagementReader::new(BufReader::new(reader));
        writer.write_all(b"unfinished").await.unwrap();
        writer.shutdown().await.unwrap();
        assert!(
            reader
                .next_line()
                .await
                .unwrap_err()
                .contains("unterminated")
        );
    }

    #[test]
    fn optional_terminal_diagnostics_interoperate_with_v1_peers() {
        #[derive(serde::Deserialize)]
        #[serde(tag = "event", rename_all = "camelCase")]
        enum LegacyEvent {
            Stopped {
                version: u32,
                request_id: u64,
                session_id: String,
                generation: u64,
            },
            Error {
                version: u32,
                request_id: Option<u64>,
                message: String,
            },
        }
        let legacy = r#"{"event":"stopped","version":1,"request_id":0,"session_id":"session","generation":1}"#;
        assert!(matches!(
            decode_line::<BridgeEvent>(legacy).unwrap(),
            BridgeEvent::Stopped { reason: None, .. }
        ));
        let new = BridgeEvent::Stopped {
            version: 1,
            request_id: 0,
            session_id: "session".into(),
            generation: 1,
            reason: Some("SocksCap module host pid 27 exited".into()),
        };
        assert!(
            matches!(decode_line::<LegacyEvent>(&encode_line(&new).unwrap()).unwrap(), LegacyEvent::Stopped { version: 1, request_id: 0, session_id, generation: 1 } if session_id == "session")
        );
        let legacy = r#"{"event":"error","version":1,"request_id":null,"message":"failure"}"#;
        assert!(matches!(
            decode_line::<BridgeEvent>(legacy).unwrap(),
            BridgeEvent::Error {
                cleanup_error: None,
                ..
            }
        ));
        let new = BridgeEvent::Error {
            version: 1,
            request_id: None,
            message: "failure".into(),
            cleanup_error: Some("inert failed".into()),
        };
        assert!(
            matches!(decode_line::<LegacyEvent>(&encode_line(&new).unwrap()).unwrap(), LegacyEvent::Error { version: 1, request_id: None, message } if message == "failure")
        );
    }
}
