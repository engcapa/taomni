//! Closed UTC days for one API project or one Console workspace. No
//! inference from a missing day, and no reconciliation against worker turns.
use super::{Result, amount, invalid};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const DAY: i64 = 86_400_000;
const FIRST_CLAUDE_DATE: i64 = 1_767_225_600_000;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Openai,
    Anthropic,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Selection {
    pub(super) provider: Provider,
    project: String,
    start_ms: i64,
    end_ms: i64,
}

impl Selection {
    pub(super) fn validate(&self, now: i64) -> Result<()> {
        let prefix = match self.provider {
            Provider::Openai => "proj_",
            Provider::Anthropic => "wrkspc_",
        };
        let name = self.project.strip_prefix(prefix).ok_or_else(invalid)?;
        if !(1..=100).contains(&name.len())
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || self.start_ms < 0
            || self.start_ms % DAY != 0
            || self.end_ms % DAY != 0
            || self.start_ms >= self.end_ms
            || self.end_ms > now - now.rem_euclid(DAY)
            || self.end_ms - self.start_ms > 31 * DAY
            || self.start_ms < now.saturating_sub(365 * DAY)
            || (self.provider == Provider::Anthropic && self.start_ms < FIRST_CLAUDE_DATE)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn url(&self, page: Option<&str>) -> Result<reqwest::Url> {
        let iso = |ms| {
            DateTime::<Utc>::from_timestamp_millis(ms)
                .map(|dt| dt.to_rfc3339_opts(SecondsFormat::Secs, true))
                .ok_or_else(invalid)
        };
        let mut url = reqwest::Url::parse(match self.provider {
            Provider::Openai => "https://api.openai.com/v1/organization/costs",
            Provider::Anthropic => "https://api.anthropic.com/v1/organizations/analytics/cost",
        })
        .map_err(|_| invalid())?;
        {
            let mut params = url.query_pairs_mut();
            match self.provider {
                Provider::Openai => {
                    params
                        .append_pair("start_time", &(self.start_ms / 1000).to_string())
                        .append_pair("end_time", &(self.end_ms / 1000).to_string())
                        .append_pair("bucket_width", "1d")
                        .append_pair("group_by", "project_id")
                        .append_pair("project_ids", &self.project)
                        .append_pair("limit", "31");
                }
                Provider::Anthropic => {
                    params
                        .append_pair("starting_at", &iso(self.start_ms)?)
                        .append_pair("ending_at", &iso(self.end_ms)?)
                        .append_pair("time_bucket_width", "1d")
                        .append_pair("group_by[]", "workspace_id")
                        .append_pair("workspace_ids[]", &self.project)
                        .append_pair("order_by", "time")
                        .append_pair("order", "asc")
                        .append_pair("limit", "100");
                }
            }
            if let Some(page) = page {
                params.append_pair("page", page);
            }
        }
        Ok(url)
    }
}

#[derive(Deserialize)]
struct Page<T> {
    object: Option<String>,
    data: Vec<T>,
    has_more: bool,
    next_page: Option<String>,
    data_refreshed_at: Option<String>,
}

#[derive(Deserialize)]
struct OpenBucket {
    object: String,
    start_time: i64,
    end_time: i64,
    results: Vec<OpenResult>,
}
#[derive(Deserialize)]
struct OpenResult {
    object: String,
    project_id: String,
    amount: OpenMoney,
    list_amount: Option<OpenMoney>,
    api_key_id: Option<serde::de::IgnoredAny>,
    line_item: Option<serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
struct OpenMoney {
    currency: String,
    value: Box<RawValue>,
}

impl OpenMoney {
    fn nano(&self) -> Result<i128> {
        if self.currency != "usd" {
            return Err(invalid());
        }
        amount::dollars(self.value.get())
    }
}

#[derive(Deserialize)]
struct ClaudeRow {
    starting_at: String,
    ending_at: String,
    group: ClaudeGroup,
    cost: ClaudeCost,
}
#[derive(Deserialize)]
struct ClaudeGroup {
    workspace_id: String,
    #[serde(flatten)]
    extra: BTreeMap<String, Option<serde::de::IgnoredAny>>,
}
#[derive(Deserialize)]
struct ClaudeCost {
    currency: String,
    amount: String,
    list_amount: String,
}

fn millis(raw: &str) -> Result<i64> {
    let time = DateTime::parse_from_rfc3339(raw).map_err(|_| invalid())?;
    if time.offset().local_minus_utc() != 0 || time.timestamp_subsec_nanos() % 1_000_000 != 0 {
        return Err(invalid());
    }
    Ok(time.timestamp_millis())
}

#[derive(Default)]
pub(super) struct Report {
    rows: BTreeMap<i64, Option<(i128, Option<i128>)>>,
    seen: BTreeSet<String>,
    refreshed: Option<i64>,
    finished: bool,
}

impl Report {
    fn record(
        &mut self,
        request: &Selection,
        start: i64,
        end: i64,
        amounts: Option<(i128, Option<i128>)>,
    ) -> Result<()> {
        if start < request.start_ms
            || end > request.end_ms
            || start % DAY != 0
            || start.checked_add(DAY) != Some(end)
            || self.rows.contains_key(&start)
        {
            return Err(invalid());
        }
        self.rows.insert(start, amounts);
        Ok(())
    }

    fn openai(&mut self, request: &Selection, data: &[u8]) -> Result<(bool, Option<String>)> {
        let page: Page<OpenBucket> = serde_json::from_slice(data).map_err(|_| invalid())?;
        if page.object.as_deref() != Some("page")
            || page.data.len() > 31
            || (page.has_more && page.data.is_empty())
        {
            return Err(invalid());
        }
        for row in page.data {
            if row.object != "bucket" || row.results.len() > 1 {
                return Err(invalid());
            }
            let charge = if let Some(item) = row.results.first() {
                if item.object != "organization.costs.result"
                    || item.project_id != request.project
                    || item.api_key_id.is_some()
                    || item.line_item.is_some()
                {
                    return Err(invalid());
                }
                Some((
                    item.amount.nano()?,
                    item.list_amount.as_ref().map(OpenMoney::nano).transpose()?,
                ))
            } else {
                None
            };
            self.record(
                request,
                row.start_time.checked_mul(1000).ok_or_else(invalid)?,
                row.end_time.checked_mul(1000).ok_or_else(invalid)?,
                charge,
            )?;
        }
        Ok((page.has_more, page.next_page))
    }

    fn anthropic(
        &mut self,
        request: &Selection,
        data: &[u8],
        now: i64,
    ) -> Result<(bool, Option<String>)> {
        let page: Page<ClaudeRow> = serde_json::from_slice(data).map_err(|_| invalid())?;
        let date = millis(page.data_refreshed_at.as_deref().ok_or_else(invalid)?)?;
        if date <= 0
            || date > now.saturating_add(60_000)
            || self.refreshed.is_some_and(|v| v != date)
            || page.data.len() > 31
            || (page.has_more && page.data.is_empty())
        {
            return Err(invalid());
        }
        self.refreshed = Some(date);
        for row in page.data {
            if row.group.workspace_id != request.project
                || row.group.extra.values().any(Option::is_some)
                || row.cost.currency != "USD"
            {
                return Err(invalid());
            }
            self.record(
                request,
                millis(&row.starting_at)?,
                millis(&row.ending_at)?,
                Some((
                    amount::cents(&row.cost.amount)?,
                    Some(amount::cents(&row.cost.list_amount)?),
                )),
            )?;
        }
        Ok((page.has_more, page.next_page))
    }

    pub(super) fn accept(
        &mut self,
        request: &Selection,
        data: &[u8],
        now: i64,
    ) -> Result<Option<String>> {
        if self.finished {
            return Err(invalid());
        }
        let (more, next) = match request.provider {
            Provider::Openai => self.openai(request, data)?,
            Provider::Anthropic => self.anthropic(request, data, now)?,
        };
        match (more, next) {
            (false, None) => {
                self.finished = true;
                Ok(None)
            }
            (true, Some(cursor))
                if (1..=1024).contains(&cursor.len())
                    && cursor.bytes().all(|b| b.is_ascii_graphic())
                    && self.seen.len() < 7
                    && self.seen.insert(cursor.clone()) =>
            {
                Ok(Some(cursor))
            }
            _ => Err(invalid()),
        }
    }

    pub(super) fn summary(self, request: &Selection) -> Result<Value> {
        if !self.finished {
            return Err(invalid());
        }
        let mut total = 0i128;
        let mut list = Some(0i128);
        let mut reported = 0usize;
        let mut days = Vec::new();
        for i in 0..(request.end_ms - request.start_ms) / DAY {
            let day = request.start_ms + i * DAY;
            let charge = self.rows.get(&day).copied().flatten();
            if let Some((amount, sticker)) = charge {
                reported += 1;
                total = total.checked_add(amount).ok_or_else(invalid)?;
                list = match (list, sticker) {
                    (Some(sum), Some(n)) => Some(sum.checked_add(n).ok_or_else(invalid)?),
                    _ => None,
                }
            }
            days.push(
                json!({"startMs":day,"amountNano":charge.map(|v|v.0.to_string()),
                "listNano":charge.and_then(|v|v.1).map(|v|v.to_string())}),
            );
        }
        Ok(
            json!({"days":days,"reportedDays":reported,"refreshedAtMs":self.refreshed,
            "amountNano":(reported>0).then(||total.to_string()),"listNano":list.filter(|_|reported>0).map(|v|v.to_string())}),
        )
    }
}
