//! The signed helper owns the wire. The guest receives one ordinary ACP
//! line per command and, only for the approved first turn, an in-memory
//! read-only stream. No guest descriptor is a native file descriptor.
use super::{Result, refused};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read};
use zeroize::{Zeroize, Zeroizing};

const MARKER: &[u8] = b"\0taomni.reviewed-workspace.v1\n";
const MAX_LINE: usize = 512 * 1024;
const MAX_BODY: usize = 128 * 1024;

type Bytes = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Initialize,
    NewSession,
    FirstPrompt,
    Ordinary,
}

pub(super) struct Input {
    stream: BufReader<Box<dyn Read>>,
    step: Step,
    command: Bytes,
    offset: usize,
    snapshot: Option<Bytes>,
    position: usize,
    failed: bool,
}

fn parse(bytes: &[u8]) -> Result<Value> {
    if bytes.contains(&0) || bytes.contains(&b'\r') {
        return Err(refused());
    }
    serde_json::from_slice(bytes).map_err(|_| refused())
}

fn request(value: &Value, id: u64, method: &str) -> bool {
    value.as_object().is_some_and(|obj| obj.len() == 4)
        && value["jsonrpc"] == "2.0"
        && value["method"] == method
        && value["id"].as_u64() == Some(id)
        && value["params"].is_object()
}

fn verify_snapshot(body: &[u8], block: &str) -> Result<()> {
    let document = parse(body)?;
    let rows = document["entries"].as_array().ok_or_else(refused)?;
    if !(2..=8).contains(&rows.len()) {
        return Err(refused());
    }
    let mut total = 0;
    for (i, item) in rows.iter().enumerate() {
        let text = item["text"].as_str().ok_or_else(refused)?;
        total += text.len();
        if !item.as_object().is_some_and(|obj| obj.len() == 2)
            || item["ordinal"].as_u64() != Some(i as u64 + 1)
            || text.trim().is_empty()
            || text.len() > 16 * 1024
            || total > 32 * 1024
            || text.replace("\r\n", "\n").contains('\r')
            || text
                .chars()
                .any(|c| matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'))
            || text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        {
            return Err(refused());
        }
    }
    // The canonical check also rejects extra, ignored and duplicate fields.
    let canonical = Zeroizing::new(format!(
        r#"{{"version":1,"entries":{}}}"#,
        document["entries"]
    ));
    let expected = json!({"untrustedReadOnlyWorkspace":{
        "version":1, "descriptor":3,"count":rows.len(),
        "sha256":hex::encode(Sha256::digest(body))
    }});
    if canonical.as_bytes() != body
        || parse(block.as_bytes())? != expected
        || block.len() != expected.to_string().len()
    {
        return Err(refused());
    }
    Ok(())
}

fn first_prompt(command: &Value, body: Option<&[u8]>) -> Result<()> {
    let params = &command["params"];
    let prompt = params["prompt"].as_array().ok_or_else(refused)?;
    if !request(command, 3, "session/prompt")
        || !params.as_object().is_some_and(|obj| obj.len() == 2)
        || !params["sessionId"]
            .as_str()
            .is_some_and(|id| !id.trim().is_empty())
        || prompt.len() != 1 + usize::from(body.is_some())
        || !prompt.iter().all(|item| {
            item.as_object().is_some_and(|obj| obj.len() == 2)
                && item["type"] == "text"
                && item["text"].is_string()
        })
    {
        return Err(refused());
    }
    if let Some(bytes) = body {
        verify_snapshot(bytes, prompt[1]["text"].as_str().ok_or_else(refused)?)?;
    }
    Ok(())
}

impl Input {
    pub(super) fn new(stream: impl Read + 'static) -> Self {
        Self {
            stream: BufReader::new(Box::new(stream)),
            step: Step::Initialize,
            command: Zeroizing::new(Vec::new()),
            offset: 0,
            position: 0,
            snapshot: None,
            failed: false,
        }
    }

    fn line(&mut self, limit: usize) -> Result<Bytes> {
        let mut bytes = Zeroizing::new(Vec::new());
        self.stream
            .by_ref()
            .take(limit as u64 + 2)
            .read_until(b'\n', &mut bytes)
            .map_err(|_| refused())?;
        if !bytes.is_empty() && (bytes.len() > limit + 1 || !bytes.ends_with(b"\n")) {
            return Err(refused());
        }
        Ok(bytes)
    }

    fn advance(&mut self) -> Result<()> {
        // The next host command (including cancellation or close) ends the
        // read window. No private prelude may be interpreted a second time.
        self.snapshot = None;
        self.position = 0;
        self.command.zeroize();
        self.offset = 0;
        let mut line = self.line(MAX_LINE)?;
        if line.is_empty() {
            return Ok(());
        }
        let mut body = None;
        if line.as_slice() == MARKER {
            if self.step != Step::FirstPrompt {
                return Err(refused());
            }
            let mut data = self.line(MAX_BODY)?;
            if data.pop() != Some(b'\n') {
                return Err(refused());
            }
            body = Some(data);
            line = self.line(MAX_LINE)?;
        }
        let command = parse(&line)?;
        // Host frames are compact JSON. Reject extra duplicate properties
        // that a map parser might otherwise ignore before exposing the line.
        if command.to_string().len() + 1 != line.len() {
            return Err(refused());
        }
        self.step = match self.step {
            Step::Initialize
                if request(&command, 1, "initialize")
                    && command["params"]["protocolVersion"] == 2
                    && command["params"]["capabilities"] == json!({}) =>
            {
                Step::NewSession
            }
            Step::NewSession
                if request(&command, 2, "session/new")
                    && command["params"] == json!({"cwd":"/","mcpServers":[]}) =>
            {
                Step::FirstPrompt
            }
            Step::FirstPrompt => {
                first_prompt(&command, body.as_ref().map(|b| b.as_slice()))?;
                Step::Ordinary
            }
            Step::Ordinary if command["jsonrpc"] == "2.0" => Step::Ordinary,
            _ => return Err(refused()),
        };
        self.snapshot = body;
        self.command = line;
        Ok(())
    }

    pub(super) fn read_command(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.failed {
            return Err(refused());
        }
        if out.is_empty() {
            return Ok(0);
        }
        if self.offset == self.command.len() {
            self.failed = true;
            self.advance()?;
            self.failed = false;
        }
        let len = out.len().min(self.command.len() - self.offset);
        out[..len].copy_from_slice(&self.command[self.offset..self.offset + len]);
        self.offset += len;
        Ok(len)
    }

    pub(super) fn available(&self) -> bool {
        !self.failed && self.offset == self.command.len() && self.snapshot.is_some()
    }

    pub(super) fn read_snapshot(&mut self, out: &mut [u8]) -> Result<usize> {
        if !self.available() {
            return Err(refused());
        }
        let bytes = self.snapshot.as_mut().ok_or_else(refused)?;
        let n = out.len().min(bytes.len() - self.position);
        out[..n].copy_from_slice(&bytes[self.position..self.position + n]);
        self.position += n;
        if self.position == bytes.len() {
            bytes.zeroize();
            self.position = 0;
        }
        Ok(n)
    }
}
