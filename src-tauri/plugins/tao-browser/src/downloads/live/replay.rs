//! Resume only a previously observed public representation. No destination
//! is provided by the management UI and no redirect or cookie is allowed.
use super::*;
use crate::downloads::{Response, strong};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

pub(super) const BASE: u32 = 0x4000_0000;

pub(super) struct Source {
    pub(super) origin: String,
    pub(super) artifact: [u8; 32],
    pub(super) digest: Option<[u8; 32]>,
    pub(super) tag: Option<String>,
    replay: Option<String>,
}

fn decode(value: String) -> Result<[u8; 32]> {
    let (name, raw) = value.trim().split_once('=').ok_or("download-checksum")?;
    if !name.eq_ignore_ascii_case("sha-256") {
        return Err("download-checksum");
    }
    let encoded = raw
        .strip_prefix(':')
        .and_then(|v| v.strip_suffix(':'))
        .unwrap_or(raw);
    STANDARD
        .decode(encoded)
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or("download-checksum")
}

impl Source {
    pub(super) fn new(
        original: String,
        address: String,
        tag: Option<String>,
        digest: Option<String>,
        total: Option<u64>,
    ) -> Result<Self> {
        let first = crate::profile::web(&original)?;
        let url = crate::profile::web(&address)?;
        // A same-origin intranet download belongs to the live native tab.
        // Never let a redirect change a public request into a private fetch,
        // or persist new local replay authority after this tab is closed.
        if first.origin() != url.origin()
            && (taomni_browser_routing::address_space::protected(&first)
                || taomni_browser_routing::address_space::protected(&url))
            || url.as_str() != address
            || first.as_str() != original
        {
            return Err("download-url");
        }
        let digest = digest.map(decode).transpose()?;
        let artifact = Sha256::digest(address.as_bytes()).into();
        let origin = url.origin().ascii_serialization();
        let tag = tag.filter(|t| {
            strong(t)
                && address == original
                && taomni_browser_routing::public_web::accepts(&url)
                && url.scheme() == "https"
                && url.query().is_none()
                && url.fragment().is_none()
                && digest.is_some()
                && total.is_some()
        });
        Ok(Self {
            origin,
            artifact,
            digest,
            replay: tag.as_ref().map(|_| address),
            tag,
        })
    }
}

impl Account {
    pub(super) fn resume(&mut self, id: Uuid) -> Result<()> {
        let (&surface, sender) = self.pages.iter().next().ok_or("download-owner")?;
        let root = self.root()?;
        let task = self
            .tasks
            .get_mut(&id)
            .filter(|task| task.can_rebind())
            .ok_or("download-stale")?;
        let address = task
            .source
            .replay
            .as_ref()
            .ok_or("download-original-only")?;
        let transfer = match self.manager.begin(
            &root,
            self.identity,
            task.source.artifact,
            true,
            true,
            task.source.digest,
            Box::new(|| {}),
        ) {
            Ok(next) => next,
            Err(reason) => {
                task.restart = reason != "download-busy";
                if task.restart {
                    task.phase(Phase::Failed);
                }
                return Err(reason);
            }
        };
        let (range, tag) = transfer.resume_headers().ok_or("download-restart")?;
        if task.source.tag.as_deref() != Some(tag)
            || task.progress.total != transfer.progress().total
            || transfer.progress().received != task.saved
        {
            task.restart = true;
            task.phase(Phase::Failed);
            return Err("download-restart");
        }
        self.next_request = self
            .next_request
            .checked_add(1)
            .filter(|&n| n < BASE)
            .ok_or("download-limit")?;
        let native = BASE + self.next_request;
        let mut data = command(b'N', native);
        let parameters = json!({"address":address, "range":range, "tag":tag});
        data.extend_from_slice(parameters.to_string().as_bytes());
        sender.try_send(data).map_err(|_| "download-busy")?;
        task.binding = Some(Binding { surface, native });
        task.range = Some(transfer);
        task.phase(Phase::Connecting);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Headers {
    status: u16,
    length: String,
    range: String,
    tag: String,
    encoding: String,
}

impl Connection {
    pub(super) fn range_event(&self, data: &[u8]) -> io::Result<()> {
        if data.len() < 5 {
            return Err(inactive());
        }
        let native = u32::from_le_bytes(data[..4].try_into().unwrap());
        if !(BASE..2 * BASE).contains(&native) {
            return Err(inactive());
        }
        let binding = Binding {
            surface: self.surface,
            native,
        };
        let mut account = self.account.lock().map_err(|_| inactive())?;
        let Some((&id, task)) = account
            .tasks
            .iter_mut()
            .find(|(_, t)| t.binding == Some(binding))
        else {
            return Err(inactive());
        };
        let transfer = task.range.as_mut().ok_or_else(inactive)?;
        let kind = data[4];
        let body = &data[5..];
        if task.restart && matches!(kind, b'H' | b'B') {
            return Ok(());
        }
        let valid = match kind {
            b'H' => {
                let header: Headers = serde_json::from_slice(body).map_err(|_| inactive())?;
                let accepted = transfer
                    .response(Response {
                        status: header.status,
                        content_length: header.length.parse().ok(),
                        content_range: Some(&header.range),
                        etag: Some(&header.tag),
                        identity_encoding: header.encoding.is_empty()
                            || header.encoding.eq_ignore_ascii_case("identity"),
                    })
                    .is_ok();
                if accepted {
                    task.phase(Phase::Receiving);
                }
                accepted
            }
            b'B' if !body.is_empty() => {
                let accepted = transfer.chunk(body).is_ok();
                if accepted {
                    task.progress = transfer.progress();
                    if task.progress.received < task.progress.total.unwrap_or_default()
                        && task.progress.received.saturating_sub(task.saved) >= 2 * 1024 * 1024
                        && transfer.checkpoint().is_ok()
                    {
                        task.saved = task.progress.received;
                    }
                }
                accepted
            }
            b'F' | b'C' | b'T' if body.is_empty() => {
                if task.sent == Some(Action::Cancel) {
                    account.discard(id).map_err(|_| inactive())?;
                } else if task.restart {
                    task.disconnect();
                } else if kind == b'T' {
                    if transfer.finish().is_ok() {
                        task.ready = task.range.take();
                        task.saved = 0;
                        task.binding = None;
                        task.sent = None;
                        task.phase(Phase::Ready);
                    } else {
                        task.restart = true;
                        task.disconnect();
                    }
                } else {
                    task.disconnect();
                }
                return Ok(());
            }
            _ => return Err(inactive()),
        };
        if !valid {
            task.restart = true;
            account
                .send(self.surface, command(b'C', native))
                .map_err(|_| inactive())?;
        }
        Ok(())
    }
}
