//! Use a named time zone for calendar windows. Legacy callers may continue
//! to supply a fixed offset with explicit inclusive millisecond endpoints.
use crate::orchestration::contract::{ErrorCode, OrchestrationError};
use jiff::{
    Span, Timestamp,
    tz::{Offset, TimeZone},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(super) fn invalid() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::InvalidInput,
        false,
        "orch.error.invalidUsageRange",
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCalendar {
    pub zone: String,
    pub days: Option<u8>,
    pub start_date: Option<String>,
    pub end_date: String,
    pub from_ms: Option<i64>,
    pub to_ms: i64,
    pub source: Option<String>,
}

pub(super) struct Window {
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub source: Option<String>,
    pub offset: i32,
    pub calendar: Option<UsageCalendar>,
    zone: TimeZone,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    source: Option<String>,
    timezone_offset_minutes: Option<i32>,
    timezone_name: Option<String>,
    calendar_days: Option<u8>,
}

fn stamp(ms: i64) -> Result<Timestamp> {
    Timestamp::from_millisecond(ms).map_err(|_| invalid())
}

impl Window {
    pub fn fixed(
        from: Option<i64>,
        to: Option<i64>,
        source: Option<&str>,
        offset: i32,
    ) -> Result<Self> {
        if !(-840..=840).contains(&offset) || from.zip(to).is_some_and(|(a, b)| a > b) {
            return Err(invalid());
        }
        from.map(stamp).transpose()?;
        to.map(stamp).transpose()?;
        Ok(Self {
            from,
            to,
            source: source.map(str::to_owned),
            offset,
            calendar: None,
            zone: TimeZone::fixed(Offset::from_seconds(offset * 60).map_err(|_| invalid())?),
        })
    }

    pub fn parse(params: &Value, now: i64) -> Result<Self> {
        let req: Request = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
        if req.source.as_ref().is_some_and(|source| {
            source.is_empty() || source.len() > 64 || source.chars().any(char::is_control)
        }) {
            return Err(invalid());
        }
        let Some(zone) = req.timezone_name else {
            if req.calendar_days.is_some() {
                return Err(invalid());
            }
            return Self::fixed(
                req.from_ms,
                req.to_ms,
                req.source.as_deref(),
                req.timezone_offset_minutes.unwrap_or_default(),
            );
        };
        if req.timezone_offset_minutes.is_some()
            || req.from_ms.is_some()
            || req.to_ms.is_some()
            || !matches!(req.calendar_days, None | Some(7 | 30 | 92))
            || zone.len() > 128
            || zone.split('/').any(|name| {
                name.is_empty()
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_+-".contains(&c))
            })
        {
            return Err(invalid());
        }
        let tz = TimeZone::get(&zone).map_err(|_| invalid())?;
        let current = stamp(now)?.to_zoned(tz.clone());
        let today = current.date();
        let first = req
            .calendar_days
            .map(|n| -> Result<i64> {
                let date = today
                    .checked_sub(Span::new().days(i64::from(n) - 1))
                    .map_err(|_| invalid())?;
                // A civil midnight can be skipped on a forward change. Resolve
                // the first valid time on that date using the zone's rules.
                let start = date.to_zoned(tz.clone()).map_err(|_| invalid())?;
                Ok(start.timestamp().as_millisecond())
            })
            .transpose()?;
        let calendar = UsageCalendar {
            zone,
            days: req.calendar_days,
            start_date: first
                .map(|ts| stamp(ts).map(|t| tz.to_datetime(t).date().to_string()))
                .transpose()?,
            end_date: today.to_string(),
            from_ms: first,
            to_ms: now,
            source: req.source.clone(),
        };
        Ok(Self {
            from: first,
            to: Some(now),
            source: req.source,
            offset: current.offset().seconds() / 60,
            zone: tz,
            calendar: Some(calendar),
        })
    }

    pub fn day(&self, ms: i64) -> Result<String> {
        Ok(self.zone.to_datetime(stamp(ms)?).date().to_string())
    }
}
