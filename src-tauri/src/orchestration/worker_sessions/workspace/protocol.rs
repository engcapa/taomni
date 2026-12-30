//! One open C++ translation unit for the fixed offline clangd program.
//! A separately authorized header remains on the sealed virtual filesystem.
//! Never service server-initiated requests, uploads, edits or command callbacks.
//! Process completion and revocation are supervised separately in runner.rs.
use super::{
    Recipe, Scope,
    language::{Answer, Query, URI},
};
use crate::orchestration::worker_sessions::Failure::{self, Failed};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use zeroize::{Zeroize, Zeroizing};

#[path = "protocol_unique.rs"]
pub(super) mod unique;
type Result<T> = std::result::Result<T, Failure>;
const MAX_FRAME: usize = 256 * 1024;
const MAX_TRAFFIC: usize = 512 * 1024;

async fn send(w: &mut (impl AsyncWrite + Unpin), mut value: Value) -> Result<()> {
    let raw = Zeroizing::new(serde_json::to_vec(&value).map_err(|_| Failed)?);
    if let Some(Value::String(code)) = value.pointer_mut("/params/textDocument/text") {
        code.zeroize();
    }
    if raw.len() > MAX_FRAME {
        return Err(Failed);
    }
    let header = format!("Content-Length: {}\r\n\r\n", raw.len());
    w.write_all(header.as_bytes()).await.map_err(|_| Failed)?;
    w.write_all(&raw).await.map_err(|_| Failed)?;
    w.flush().await.map_err(|_| Failed)
}

struct Messages<R> {
    reader: BufReader<R>,
    remaining: usize,
    received: usize,
    paired: bool,
    renaming: bool,
}
impl<R: AsyncRead + Unpin> Messages<R> {
    fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            remaining: MAX_TRAFFIC,
            received: 0,
            paired: false,
            renaming: false,
        }
    }

    async fn read(&mut self) -> Result<Value> {
        if self.received >= 64 {
            return Err(Failed);
        }
        self.received += 1;
        let mut header = Vec::new();
        (&mut self.reader)
            .take(64)
            .read_until(b'\n', &mut header)
            .await
            .map_err(|_| Failed)?;
        let count = std::str::from_utf8(&header)
            .ok()
            .and_then(|v| v.strip_prefix("Content-Length: "))
            .and_then(|v| v.strip_suffix("\r\n"))
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (2..=MAX_FRAME).contains(n) && *n <= self.remaining)
            .ok_or(Failed)?;
        let mut separator = [0u8; 2];
        self.reader
            .read_exact(&mut separator)
            .await
            .map_err(|_| Failed)?;
        if separator != *b"\r\n" {
            return Err(Failed);
        }
        self.remaining -= count;
        let mut raw = Zeroizing::new(vec![0; count]);
        self.reader.read_exact(&mut raw).await.map_err(|_| Failed)?;
        if self.paired && !unique::valid(&raw) {
            return Err(Failed);
        }
        let row: Value = serde_json::from_slice(&raw).map_err(|_| Failed)?;
        if row["jsonrpc"] != "2.0" || row.get("error").is_some() {
            return Err(Failed);
        }
        Ok(row)
    }

    async fn result(&mut self, id: u8) -> Result<Value> {
        loop {
            let mut row = self.read().await?;
            if row.get("method").is_some() {
                if row.get("id").is_some() || row.get("result").is_some() {
                    return Err(Failed);
                }
                if self.renaming && row["method"] == "textDocument/publishDiagnostics" {
                    let args = &row["params"];
                    if args.get("version").is_some_and(|v| *v != 1)
                        || args["diagnostics"].as_array().is_none_or(|list| {
                            list.iter()
                                .any(|d| !matches!(d["severity"].as_u64(), Some(2..=4)))
                        })
                    {
                        return Err(Failed);
                    }
                }
                match row["method"].as_str() {
                    Some("textDocument/publishDiagnostics" | "textDocument/clangd.fileStatus")
                        if row["params"]["uri"] == URI =>
                    {
                        continue;
                    }
                    Some("window/logMessage" | "$/progress") => continue,
                    _ => return Err(Failed),
                }
            }
            if row["id"] != id
                || row.as_object().is_none_or(|m| m.len() != 3)
                || row.get("result").is_none()
            {
                return Err(Failed);
            }
            return Ok(row["result"].take());
        }
    }
}

fn initialized(data: &Value, scope: Scope) -> bool {
    let caps = &data["capabilities"];
    let action = match scope {
        Scope::Definition => "definitionProvider",
        Scope::References => "referencesProvider",
        Scope::Rename => "renameProvider",
        _ => return false,
    };
    let server = &data["serverInfo"];
    server["name"] == "clangd"
        && server["version"].as_str().is_some_and(|version| {
            version.len() <= 512 && version.split_whitespace().any(|v| v.starts_with("18."))
        })
        && data.get("offsetEncoding").is_none_or(|v| v == "utf-16")
        && caps.get("positionEncoding").is_none_or(|v| v == "utf-16")
        && (caps[action] == true || caps[action].is_object())
}

pub(super) async fn exchange(
    output: impl AsyncRead + Unpin,
    input: impl AsyncWrite + Unpin,
    recipe: Recipe,
    query: &Query,
    source: &[u8],
    binding: String,
) -> Result<Answer> {
    exchange_files(output, input, recipe, query, source, None, binding).await
}

pub(super) async fn exchange_files(
    output: impl AsyncRead + Unpin,
    input: impl AsyncWrite + Unpin,
    recipe: Recipe,
    query: &Query,
    source: &[u8],
    header: Option<(&str, &[u8])>,
    binding: String,
) -> Result<Answer> {
    exchange_unit(
        output,
        input,
        recipe,
        query,
        source,
        header.map(Headers::One),
        binding,
    )
    .await
}

#[derive(Clone, Copy)]
pub(super) enum Headers<'a> {
    One((&'a str, &'a [u8])),
    Tree(&'a [(String, zeroize::Zeroizing<Vec<u8>>)]),
}

pub(super) async fn exchange_unit(
    output: impl AsyncRead + Unpin,
    mut input: impl AsyncWrite + Unpin,
    recipe: Recipe,
    query: &Query,
    source: &[u8],
    header: Option<Headers<'_>>,
    binding: String,
) -> Result<Answer> {
    let text = std::str::from_utf8(source).map_err(|_| Failed)?;
    query.verify(recipe, text).map_err(|_| Failed)?;
    let first = match header {
        Some(Headers::One((name, data))) => {
            query
                .verify_pair(recipe, source, name, data)
                .map_err(|_| Failed)?;
            Scope::Definition
        }
        Some(Headers::Tree(files)) => {
            query
                .verify_group(recipe, source, files)
                .map_err(|_| Failed)?;
            Scope::Definition
        }
        None => recipe.scope(),
    };
    let (method, params) = query.request(first).map_err(|_| Failed)?;
    let mut messages = Messages::new(output);
    messages.paired = header.is_some();
    let renaming = matches!(header, Some(Headers::Tree(_))) && recipe.scope() == Scope::Rename;
    messages.renaming = renaming;
    send(&mut input,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "processId":null,"rootUri":"file:///review",
        "capabilities":{"general":{"positionEncodings":["utf-16"]},"offsetEncoding":["utf-16"],
            "workspace":{"applyEdit":false,"workspaceEdit":{"documentChanges":false}}},
        "initializationOptions":{"fallbackFlags":["-std=c++17","-nostdinc","-nostdinc++","-fno-modules"]}
    }})).await?;
    let capabilities = messages.result(1).await?;
    if !initialized(&capabilities, recipe.scope())
        || !initialized(&capabilities, first)
        || (renaming && !initialized(&capabilities, Scope::References))
    {
        return Err(Failed);
    }
    send(
        &mut input,
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    )
    .await?;
    send(
        &mut input,
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"languageId":"cpp","version":1,"text":text}
        }}),
    )
    .await?;
    send(
        &mut input,
        json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}),
    )
    .await?;
    let result = messages.result(2).await?;
    let (answer, shutdown) = if let Some(pair) = header {
        match pair {
            Headers::One(file) => query.confirm_header_definition(file, &result),
            Headers::Tree(files) => query.confirm_set_definition(files, &result),
        }
        .map_err(|_| Failed)?;
        let references = if recipe.scope() == Scope::References || renaming {
            let (method, params) = query.request(Scope::References).map_err(|_| Failed)?;
            send(
                &mut input,
                json!({"jsonrpc":"2.0","id":3,"method":method,"params":params}),
            )
            .await?;
            Some(messages.result(3).await?)
        } else {
            None
        };
        let answer = match pair {
            Headers::One(file) => {
                query.parse_pair(recipe, source, file, &result, references.as_ref(), binding)
            }
            Headers::Tree(files) if renaming => {
                let checked = query
                    .rename_evidence(
                        recipe,
                        source,
                        files,
                        &result,
                        references.as_ref().ok_or(Failed)?,
                        binding,
                    )
                    .map_err(|_| Failed)?;
                let (method, params) = query.request(Scope::Rename).map_err(|_| Failed)?;
                send(
                    &mut input,
                    json!({"jsonrpc":"2.0","id":4,"method":method,"params":params}),
                )
                .await?;
                let edits = messages.result(4).await?;
                query.confirm_rename(checked, source, files, &edits)
            }
            Headers::Tree(files) => {
                query.parse_headers(recipe, source, files, &result, references.as_ref(), binding)
            }
        }
        .map_err(|_| Failed)?;
        (
            answer,
            if renaming {
                5
            } else if references.is_some() {
                4
            } else {
                3
            },
        )
    } else {
        (
            query
                .parse(recipe, text, &result, binding)
                .map_err(|_| Failed)?,
            3,
        )
    };
    send(&mut input,json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":URI}}})).await?;
    send(
        &mut input,
        json!({"jsonrpc":"2.0","id":shutdown,"method":"shutdown","params":null}),
    )
    .await?;
    if !messages.result(shutdown).await?.is_null() {
        return Err(Failed);
    }
    send(
        &mut input,
        json!({"jsonrpc":"2.0","method":"exit","params":null}),
    )
    .await?;
    input.shutdown().await.map_err(|_| Failed)?;
    drop(input);
    if !messages
        .reader
        .fill_buf()
        .await
        .map_err(|_| Failed)?
        .is_empty()
    {
        return Err(Failed);
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "protocol_pair_tests.rs"]
mod pair_tests;
#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "protocol_rename_tests.rs"]
mod rename_tests;

#[cfg(test)]
#[path = "protocol_set_tests.rs"]
mod set_tests;
