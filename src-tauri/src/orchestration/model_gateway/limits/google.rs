//! Gemini returns google.rpc details inside a 429 response. Keep these
//! separate from Messages and Responses. A hint can extend a hold, never
//! clear one, approve a request, resend a prompt or create a charge.
use super::{Kind, OrchestrationStore, Result, Scope, denied, save, signal};
use serde::Deserialize;

// The shared reader times out after two seconds. Bound the additional
// writer handoff as well so a crashed read cannot block owner review forever.
pub(super) const READ_FENCE_MS: i64 = 5_000;
const MAX_DELAY_MS: i64 = 31 * 86_400_000;

#[derive(PartialEq, Eq, Debug)]
pub(in crate::orchestration::model_gateway) struct Details {
    quota: bool,
    delay_ms: Option<i64>,
}

#[derive(Deserialize)]
struct Envelope {
    error: Error,
}

#[derive(Deserialize)]
struct Error {
    code: u16,
    status: String,
    details: Vec<Detail>,
}

#[derive(Deserialize)]
#[serde(tag = "@type")]
enum Detail {
    #[serde(rename = "type.googleapis.com/google.rpc.RetryInfo")]
    Retry {
        #[serde(rename = "retryDelay")]
        delay: String,
    },
    #[serde(rename = "type.googleapis.com/google.rpc.QuotaFailure")]
    Quota { violations: Vec<Violation> },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Violation {
    quota_metric: Option<String>,
    quota_id: Option<String>,
    subject: Option<String>,
}

impl Violation {
    fn identified(&self) -> bool {
        [&self.quota_metric, &self.quota_id, &self.subject]
            .into_iter()
            .flatten()
            .any(|s| !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
    }
}

// ProtoJSON Duration is in seconds with at most nine fractional digits.
// Round each positive partial millisecond up without floating point.
fn duration_ms(value: &str) -> Option<i64> {
    let raw = value.strip_suffix('s')?;
    let (whole, nanos) = if let Some((integer, decimal)) = raw.split_once('.') {
        if decimal.is_empty() || decimal.len() > 9 || !decimal.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = decimal.parse::<i64>().ok()? * 10_i64.pow(9 - decimal.len() as u32);
        (integer, n)
    } else {
        (raw, 0)
    };
    if whole.is_empty()
        || whole.len() > 7
        || whole.len() > 1 && whole.starts_with('0')
        || !whole.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let delay = whole.parse::<i64>().ok()? * 1000 + (nanos + 999_999) / 1_000_000;
    (1..=MAX_DELAY_MS).contains(&delay).then_some(delay)
}

fn parse(bytes: &[u8]) -> Option<Details> {
    let Error {
        code,
        status,
        details,
    } = serde_json::from_slice::<Envelope>(bytes).ok()?.error;
    if code != 429 || status != "RESOURCE_EXHAUSTED" || details.len() > 16 {
        return None;
    }
    let mut quota = false;
    let mut delay_ms = None;
    for detail in details {
        match detail {
            Detail::Retry { delay } if delay_ms.is_none() => delay_ms = Some(duration_ms(&delay)?),
            Detail::Quota { violations } if !quota => {
                if violations.is_empty()
                    || violations.len() > 32
                    || !violations.iter().all(Violation::identified)
                {
                    return None;
                }
                quota = true;
            }
            Detail::Other => (),
            _ => return None,
        }
    }
    (quota || delay_ms.is_some()).then_some(Details { quota, delay_ms })
}

pub(in crate::orchestration::model_gateway) async fn details(
    response: &mut reqwest::Response,
) -> Option<Details> {
    let bytes = signal::body(response).await?;
    parse(&bytes)
}

impl Scope {
    pub(in crate::orchestration::model_gateway) fn google_details(
        &self,
        store: &OrchestrationStore,
        revision: &str,
        details: Option<Details>,
        now: i64,
    ) -> Result<()> {
        if self.source != "generateContent" {
            return Err(denied());
        }
        let Some(mut hold) = self.hold(store)? else {
            return Ok(());
        };
        // A second 429 may finish reading first. Revisions are single use.
        // A later owner decision discards all abandoned reads.
        if hold.google_reads.remove(revision).is_none() {
            return Ok(());
        }
        if let Some(Details { quota, delay_ms }) = details {
            if quota {
                hold.cause = Kind::ResourceQuota;
            }
            if let Some(delay) = delay_ms {
                let until = now
                    .max(hold.observed)
                    .checked_add(delay)
                    .ok_or_else(denied)?;
                hold.retry_at = hold.retry_at.max(Some(until));
            }
        }
        hold.manual = true;
        hold.bump();
        save(store, &self.key(), hold, now)?;
        self.event(store, now)
    }
}

#[cfg(test)]
#[path = "google_tests.rs"]
mod tests;
