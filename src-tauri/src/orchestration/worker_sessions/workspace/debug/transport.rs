//! Strict, sequential DAP client. Only the fixed GDB recipe can be called.
//! Output events, memory references and executable paths never leave Core.
use crate::orchestration::worker_sessions::Failure::{self, Failed};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Failure>;

pub(super) struct Client<R, W, F> {
    lines: BufReader<R>,
    writer: W,
    current: F,
    sent: u32,
    commands: u32,
    received: u32,
    bytes: usize,
}

impl<R, W, F> Client<R, W, F>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Fn() -> Result<()>,
{
    pub(super) fn new(input: R, writer: W, current: F, commands: u32) -> Self {
        Self {
            lines: BufReader::new(input),
            writer,
            current,
            sent: 0,
            commands,
            received: 0,
            bytes: 0,
        }
    }

    async fn frame(&mut self) -> Result<Value> {
        (self.current)()?;
        self.received += 1;
        if self.received > 128 {
            return Err(Failed);
        }
        let mut header = Vec::new();
        (&mut self.lines)
            .take(48)
            .read_until(b'\n', &mut header)
            .await
            .map_err(|_| Failed)?;
        let text = std::str::from_utf8(&header)
            .ok()
            .and_then(|s| s.strip_prefix("Content-Length: "))
            .and_then(|s| s.strip_suffix("\r\n"))
            .filter(|s| !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or(Failed)?;
        let n = text
            .parse::<usize>()
            .ok()
            .filter(|n| (2..=65536).contains(n))
            .ok_or(Failed)?;
        self.bytes += n;
        let mut separator = [0u8; 2];
        self.lines
            .read_exact(&mut separator)
            .await
            .map_err(|_| Failed)?;
        if separator != *b"\r\n" || self.bytes > 512 * 1024 {
            return Err(Failed);
        }
        let mut payload = Zeroizing::new(vec![0; n]);
        self.lines
            .read_exact(&mut payload)
            .await
            .map_err(|_| Failed)?;
        (self.current)()?;
        if !super::super::protocol::unique::valid(&payload) {
            return Err(Failed);
        }
        let message: Value = serde_json::from_slice(&payload).map_err(|_| Failed)?;
        if message["seq"] != self.received
            || !matches!(message["type"].as_str(), Some("response" | "event"))
        {
            return Err(Failed);
        }
        Ok(message)
    }

    // GDB may report a stop before or after its response. Retain exactly
    // the requested event for this request, never for a future command.
    async fn request(
        &mut self,
        command: &'static str,
        args: Value,
        expected: Option<&'static str>,
    ) -> Result<(Value, Option<Value>)> {
        (self.current)()?;
        self.sent += 1;
        let raw = Zeroizing::new(
            serde_json::to_vec(&json!({
                "type":"request", "seq":self.sent, "command":command, "arguments":args
            }))
            .map_err(|_| Failed)?,
        );
        if self.sent > self.commands || self.sent > 30 || raw.len() > 1024 {
            return Err(Failed);
        }
        self.writer
            .write_all(format!("Content-Length: {}\r\n\r\n", raw.len()).as_bytes())
            .await
            .map_err(|_| Failed)?;
        (self.current)()?;
        self.writer.write_all(&raw).await.map_err(|_| Failed)?;
        self.writer.flush().await.map_err(|_| Failed)?;
        let (mut answer, mut event) = (None, None);
        loop {
            let mut row = self.frame().await?;
            if row["type"] == "response" {
                if answer.is_some()
                    || row["request_seq"] != self.sent
                    || row["command"] != command
                    || row["success"] != true
                    || row.get("event").is_some()
                {
                    return Err(Failed);
                }
                answer = Some(
                    row.as_object_mut()
                        .ok_or(Failed)?
                        .remove("body")
                        .unwrap_or(Value::Null),
                );
            } else {
                if row.get("request_seq").is_some() || row.get("command").is_some() {
                    return Err(Failed);
                }
                let name = row["event"].as_str().ok_or(Failed)?;
                if Some(name) == expected {
                    if event.is_some() {
                        return Err(Failed);
                    }
                    event = Some(
                        row.as_object_mut()
                            .ok_or(Failed)?
                            .remove("body")
                            .unwrap_or(Value::Null),
                    );
                } else {
                    match name {
                        "output" | "module" | "breakpoint" | "loadedSource" => {}
                        "thread" if row["body"]["reason"] == "started" && command == "launch" => {}
                        "process" if command == "launch" => {}
                        "continued" if matches!(command, "launch" | "next" | "continue") => {}
                        "thread" | "exited" | "terminated" if command == "disconnect" => {}
                        _ => return Err(Failed),
                    }
                }
            }
            if event.is_some() == expected.is_some()
                && let Some(body) = answer.take()
            {
                (self.current)()?;
                return Ok((body, event));
            }
        }
    }

    pub(super) async fn call(&mut self, command: &'static str, args: Value) -> Result<Value> {
        self.request(command, args, None).await.map(|r| r.0)
    }

    pub(super) async fn wait(
        &mut self,
        command: &'static str,
        args: Value,
        event: &'static str,
    ) -> Result<(Value, Value)> {
        let (body, event) = self.request(command, args, Some(event)).await?;
        Ok((body, event.ok_or(Failed)?))
    }

    pub(super) async fn close(mut self) -> Result<()> {
        self.call("disconnect", json!({"terminateDebuggee":true}))
            .await?;
        if self.sent != self.commands {
            return Err(Failed);
        }
        self.writer.shutdown().await.map_err(|_| Failed)?;
        // No other command is outstanding. Drain the bounded terminal
        // notifications until adapter EOF. Reject a second response.
        while !self.lines.fill_buf().await.map_err(|_| Failed)?.is_empty() {
            let row = self.frame().await?;
            if row["type"] != "event"
                || !matches!(
                    row["event"].as_str(),
                    Some("thread" | "exited" | "terminated" | "output" | "module" | "breakpoint")
                )
            {
                return Err(Failed);
            }
        }
        (self.current)()
    }
}
