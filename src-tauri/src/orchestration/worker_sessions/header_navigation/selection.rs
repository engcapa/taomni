//! A candidate must correspond to an actual position in one sealed
//! clangd result. An identical token elsewhere does not authorize access.
use super::{Result, denied};
use crate::orchestration::{executor::EphemeralSecretFilter, pty_catalog, search_projection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum View {
    PublicHeader,
    PublicHeaders,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Origin,
    Definition,
    Reference,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Selection {
    view: View,
    kind: Kind,
    pub ordinal: u8,
    occurrence: u8,
    line: u32,
    character: u32,
    identifier: String,
    pub sha256: String,
}

fn word(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn safe(s: &str) -> bool {
    let lowered = Zeroizing::new(s.to_ascii_lowercase());
    !s.is_empty()
        && s.len() <= 240
        && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
        && !s.contains(['"', '\'', '#', '\\', '/', '@', '\x60'])
        && !pty_catalog::sensitive(s)
        && !search_projection::restricted(s, &EphemeralSecretFilter::new(0, vec![]))
        && ![
            "secret",
            "passwd",
            "password",
            "privatekey",
            "private_key",
            "auth_token",
            "credential",
            "token",
            "cookie",
            "bearer",
            "api_key",
            "apikey",
            "authkey",
            "authorization",
        ]
        .iter()
        .any(|key| lowered.contains(*key))
        && !s
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|token| token.len() >= 24)
}

pub(super) fn public_label(s: &str, source: bool) -> bool {
    let suffix = if source {
        s.ends_with(".cpp")
    } else {
        s.ends_with(".h") || s.ends_with(".hpp")
    };
    suffix
        && s.len() <= 120
        && safe(s)
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl Selection {
    fn range(&self) -> Value {
        json!({"start":{"line":self.line,"character":self.character},
            "end":{"line":self.line,"character":self.character + self.identifier.len() as u32}})
    }

    pub(super) fn validate(&self, result: &Value) -> Result<()> {
        if self.ordinal > 8
            || self.line >= 8192
            || self.character >= 240
            || !word(&self.identifier)
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || result["view"] != json!(self.view)
            || result["query"]["identifier"] != self.identifier
            || result["query"]["dryRun"] != false
            || result["query"].get("replacement").is_some()
            || result["exitCode"] != 0
            || !matches!(
                result["action"].as_str(),
                Some("lsp.definition" | "lsp.references")
            )
        {
            return Err(denied());
        }
        let multiple = self.view == View::PublicHeaders;
        let at = usize::from(self.ordinal.saturating_sub(1));
        let hash = if self.ordinal == 0 {
            &result["sha256"]
        } else if multiple {
            &result["headerDigests"][at]
        } else if self.ordinal == 1 {
            &result["headerSha256"]
        } else {
            return Err(denied());
        };
        if hash.as_str() != Some(self.sha256.as_str()) {
            return Err(denied());
        }
        let found = match self.kind {
            Kind::Origin if self.ordinal == 0 && self.occurrence == 0 => {
                result["query"]["position"] == self.range()["start"]
            }
            Kind::Definition if self.ordinal != 0 && self.occurrence == 0 => {
                let item = &result["headerDefinition"];
                if multiple {
                    item["ordinal"] == self.ordinal && item["range"] == self.range()
                } else {
                    *item == self.range()
                }
            }
            Kind::Reference
                if (1..=128).contains(&self.occurrence) && result["action"] == "lsp.references" =>
            {
                let refs = &result["references"];
                let group = if self.ordinal == 0 {
                    &refs["source"]
                } else if multiple {
                    &refs["headers"][at]
                } else {
                    &refs["header"]
                };
                group.as_array().is_some_and(|rows| {
                    rows.len() <= 128
                        && rows.get(usize::from(self.occurrence - 1)) == Some(&self.range())
                })
            }
            _ => false,
        };
        if !found {
            return Err(denied());
        }
        Ok(())
    }

    // Restrict the entire disclosed line to simple printable ASCII. In this
    // subset byte, UTF-16 and scalar positions agree. Do not trim or clip.
    pub(super) fn line(&self, bytes: &[u8]) -> Result<Zeroizing<String>> {
        let row = std::str::from_utf8(bytes)
            .map_err(|_| denied())?
            .lines()
            .nth(self.line as usize)
            .ok_or_else(denied)?;
        if !safe(row) || !word(&self.identifier) {
            return Err(denied());
        }
        let start = self.character as usize;
        let end = start
            .checked_add(self.identifier.len())
            .ok_or_else(denied)?;
        let boundary = |b: &u8| !b.is_ascii_alphanumeric() && !matches!(*b, b'_' | b'$');
        if row.get(start..end) != Some(self.identifier.as_str())
            || !row.as_bytes()[..start].last().is_none_or(boundary)
            || !row.as_bytes().get(end).is_none_or(boundary)
        {
            return Err(denied());
        }
        Ok(Zeroizing::new(row.to_owned()))
    }
}
