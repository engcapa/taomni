//! An explicit, owner-only projection of one complete manual read.
//! The automatic poll does not retain comment text.
use super::{BTreeSet, Failure, Value, oid};
use crate::orchestration::{executor::EphemeralSecretFilter, search_projection::restricted};
use serde::{Deserialize, Serialize};
use serde_json::json;
use zeroize::Zeroizing;

const ROWS: usize = 8;
const MAX_TEXT: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    Reviews,
    Discussion,
    Inline,
}

struct Record {
    id: u64,
    relation: &'static str,
    review: Option<&'static str>,
    at: Option<i64>,
    visibility: &'static str,
    body: Option<Zeroizing<String>>,
}

pub(in crate::orchestration::pr_poll) struct Feedback {
    reviews: Vec<Record>,
    discussion: Vec<Record>,
    inline: Vec<Record>,
}

struct Screen<'a> {
    head: &'a str,
    secret: Option<&'a str>,
    filter: EphemeralSecretFilter,
}

impl Screen<'_> {
    fn classify(&self, kind: Kind, row: &Value) -> &'static str {
        if kind == Kind::Discussion {
            return "discussion";
        }
        let Some(head) = row["commit_id"].as_str().filter(|v| oid(v)) else {
            return "unlinked";
        };
        if head != self.head {
            return "previous";
        }
        if kind == Kind::Inline {
            let Some(original) = row["original_commit_id"].as_str().filter(|v| oid(v)) else {
                return "unlinked";
            };
            if original != self.head || row.get("line").is_some_and(Value::is_null) {
                return "previous";
            }
        }
        "current"
    }

    fn publishable(&self, s: &str) -> bool {
        let lower = s.to_ascii_lowercase();
        !restricted(s, &self.filter)
            && !crate::orchestration::pty_catalog::sensitive(s)
            && !self
                .secret
                .is_some_and(|secret| !secret.is_empty() && s.contains(secret))
            && !s.contains([
                '<', '>', '@', '[', ']', '\u{061c}', '\u{feff}', '\u{2028}', '\u{2029}', '\\',
            ])
            && !s
                .chars()
                .any(|ch| matches!(ch,'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'))
            && !s
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
            && ![
                "www.",
                "://",
                "data:",
                "javascript:",
                "file:",
                "mailto:",
                "```",
                "-----",
                "ghs_",
                "ghu_",
                "ghr_",
                "gho_",
                "private key",
                "access token",
                "authorization:",
                "set-cookie",
                "password:",
                "password=",
                "/home/",
                "/users/",
            ]
            .iter()
            .any(|needle| lower.contains(needle))
            && !s
                .split(|c: char| {
                    !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.' | '/' | '+' | '=')
                })
                .any(|word| {
                    word.len() > 32 || word.bytes().filter(u8::is_ascii_digit).count() >= 12
                })
    }

    fn record(&self, kind: Kind, row: &Value, id: u64) -> Record {
        let relation = self.classify(kind, row);
        let review = (kind == Kind::Reviews).then(|| match row["state"].as_str() {
            Some("APPROVED") => "approved",
            Some("CHANGES_REQUESTED") => "changesRequested",
            Some("COMMENTED") => "commented",
            Some("DISMISSED") => "dismissed",
            _ => "other",
        });
        let date = if kind == Kind::Reviews {
            "submitted_at"
        } else {
            "created_at"
        };
        let at = row[date]
            .as_str()
            .filter(|v| v.len() <= 40)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|v| v.timestamp_millis())
            .filter(|v| (1..8_640_000_000_000_000).contains(v));
        let mut body = None;
        let visibility = if !matches!(relation, "current" | "discussion") {
            "unrelated"
        } else if matches!(review, Some("dismissed" | "other")) {
            "inactive"
        } else if let Some(s) = row["body"].as_str() {
            if s.len() > MAX_TEXT {
                "long"
            } else if s.trim().is_empty() {
                "empty"
            } else {
                let normalized = Zeroizing::new(s.replace("\r\n", "\n"));
                if self.publishable(&normalized) {
                    body = Some(normalized);
                    "shown"
                } else {
                    "withheld"
                }
            }
        } else if row.get("body").is_none_or(Value::is_null) {
            "empty"
        } else {
            "withheld"
        };
        Record {
            id,
            relation,
            review,
            at,
            visibility,
            body,
        }
    }

    fn rows(&self, kind: Kind, rows: &[Value]) -> Result<Vec<Record>, Failure> {
        if rows.len() > 1000 {
            return Err(Failure::Read);
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row["id"]
                .as_u64()
                .filter(|v| *v > 0 && seen.insert(*v))
                .ok_or(Failure::Read)?;
            out.push(self.record(kind, row, id));
        }
        out.sort_by_key(|entry| std::cmp::Reverse(entry.id));
        Ok(out)
    }
}

impl Feedback {
    pub(in crate::orchestration::pr_poll) fn capture(
        head: &str,
        secret: Option<&str>,
        reviews: &[Value],
        discussion: &[Value],
        inline: &[Value],
    ) -> Result<Self, Failure> {
        if !oid(head) {
            return Err(Failure::Read);
        }
        let screen = Screen {
            head,
            secret,
            filter: EphemeralSecretFilter::new(0, vec![]),
        };
        Ok(Self {
            reviews: screen.rows(Kind::Reviews, reviews)?,
            discussion: screen.rows(Kind::Discussion, discussion)?,
            inline: screen.rows(Kind::Inline, inline)?,
        })
    }

    pub(super) fn page(&self, kind: Kind, offset: usize) -> Option<Value> {
        let all = match kind {
            Kind::Reviews => &self.reviews,
            Kind::Discussion => &self.discussion,
            Kind::Inline => &self.inline,
        };
        let total = all.len();
        if offset % ROWS != 0 || (offset != 0 && offset >= total) {
            return None;
        }
        let end = (offset + ROWS).min(total);
        let rows: Vec<Value> = all[offset..end]
            .iter()
            .map(|v| {
                json!({
                    "id":v.id.to_string(),"relation":v.relation,"review":v.review,
                    "atMs":v.at,"visibility":v.visibility,"text":v.body.as_ref().map(|s|s.as_str())
                })
            })
            .collect();
        Some(
            json!({"category":kind,"offset":offset,"total":total,"rows":rows,"next":(end<total).then_some(end)}),
        )
    }
}

#[cfg(test)]
mod tests;

pub(super) struct LogScreen<'a>(Screen<'a>);

impl<'a> LogScreen<'a> {
    pub(super) fn new(secret: Option<&'a str>) -> Self {
        Self(Screen {
            head: "",
            secret,
            filter: EphemeralSecretFilter::new(0, vec![]),
        })
    }

    pub(super) fn allowed(&self, line: &str, text: &str) -> bool {
        self.0.publishable(text)
            && !restricted(line, &self.0.filter)
            && !self
                .0
                .secret
                .is_some_and(|secret| !secret.is_empty() && line.contains(secret))
    }
}
