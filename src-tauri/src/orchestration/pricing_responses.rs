//! A Responses tariff is usable only with a correlated gateway observation.
//! No service preference, Messages profile or model family implies a price.
use super::ModelPriceRate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResponseService {
    Default,
    Flex,
    Scale,
    Priority,
    Fast,
    Ultrafast,
}

impl ResponseService {
    fn reported(code: u32) -> Option<Self> {
        // Values stored by model_gateway::measurement::ResponseTier (v42).
        // An "auto" reply still does not identify a concrete service.
        match code {
            1 => Some(Self::Default),
            2 => Some(Self::Flex),
            3 => Some(Self::Scale),
            4 => Some(Self::Priority),
            5 => Some(Self::Fast),
            6 => Some(Self::Ultrafast),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResponseWriteRates {
    pub thirty_minute_nano_per_token: u128,
    pub twelve_hour_nano_per_token: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResponsesRate {
    pub service_tier: ResponseService,
    pub input_nano_per_token: u128,
    pub cache_read_nano_per_token: u128,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub cache_write_nano_per_token: Option<u128>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub cache_write_by_lifetime: Option<ResponseWriteRates>,
    pub output_nano_per_token: u128,
}

pub(super) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

#[derive(Debug, Clone, Copy)]
pub(in crate::orchestration) struct ResponseCounts {
    pub tier: u32,
    pub ordinary: u64,
    pub cached: u64,
    pub writes: u64,
    pub lifetimes: Option<(u32, u32)>,
    // Includes reasoning. It is never billed a second time.
    pub output: u64,
}

impl ModelPriceRate {
    pub(in crate::orchestration) fn per_service(&self) -> bool {
        self.messages_by_service.is_some() || self.responses_by_service.is_some()
    }

    pub(super) fn valid_responses(&self, signed: bool, max: u128) -> bool {
        let Some(rows) = &self.responses_by_service else {
            return true;
        };
        let mut known = BTreeSet::new();
        signed
            && self.messages_by_service.is_none()
            && self.cache_write_by_lifetime.is_none()
            && (1..=6).contains(&rows.len())
            && rows.iter().all(|row| {
                known.insert(row.service_tier)
                    && row.input_nano_per_token <= max
                    && row.cache_read_nano_per_token <= max
                    && row.output_nano_per_token <= max
                    && match (row.cache_write_nano_per_token, row.cache_write_by_lifetime) {
                        (Some(flat), None) => flat <= max,
                        (None, Some(pair)) => {
                            pair.thirty_minute_nano_per_token <= max
                                && pair.twelve_hour_nano_per_token <= max
                        }
                        _ => false,
                    }
            })
    }

    pub(in crate::orchestration) fn response_nano(&self, counts: ResponseCounts) -> Option<u128> {
        let service = ResponseService::reported(counts.tier)?;
        let rate = self
            .responses_by_service
            .as_ref()?
            .iter()
            .find(|rate| rate.service_tier == service)?;
        if counts
            .lifetimes
            .is_some_and(|(short, long)| u64::from(short) + u64::from(long) != counts.writes)
        {
            return None;
        }
        let cost = |n: u64, price: u128| u128::from(n).checked_mul(price);
        let write_cost = match (
            rate.cache_write_nano_per_token,
            rate.cache_write_by_lifetime,
        ) {
            (Some(flat), None) => cost(counts.writes, flat)?,
            (None, Some(_)) if counts.writes == 0 => 0,
            (None, Some(pair)) => {
                let (short, long) = counts.lifetimes?;
                cost(short.into(), pair.thirty_minute_nano_per_token)?
                    .checked_add(cost(long.into(), pair.twelve_hour_nano_per_token)?)?
            }
            _ => return None,
        };
        cost(counts.ordinary, rate.input_nano_per_token)?
            .checked_add(cost(counts.cached, rate.cache_read_nano_per_token)?)?
            .checked_add(write_cost)?
            .checked_add(cost(counts.output, rate.output_nano_per_token)?)
    }
}
