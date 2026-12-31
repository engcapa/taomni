//! Signed per-service Messages prices. An explicit pair replaces the entire
//! token schedule. A partial match never inherits a rate from another tier.
use super::{CacheWriteRates, ModelPriceRate, split_rates};
use crate::orchestration::usage_ledger::messages::Profile;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceTier {
    Standard,
    Priority,
    Batch,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Speed {
    Standard,
    Fast,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MessagesRate {
    pub service_tier: ServiceTier,
    pub speed: Speed,
    pub input_nano_per_token: u128,
    pub output_nano_per_token: u128,
    pub cache_read_nano_per_token: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_nano_per_token: Option<u128>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "split_rates"
    )]
    pub cache_write_by_lifetime: Option<CacheWriteRates>,
}

pub(super) fn rows<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<Vec<MessagesRate>>, D::Error> {
    Vec::<MessagesRate>::deserialize(de).map(Some)
}

impl ModelPriceRate {
    pub(in crate::orchestration) fn uses_lifetimes(&self) -> bool {
        self.cache_write_by_lifetime.is_some()
            || self
                .responses_by_service
                .iter()
                .flatten()
                .any(|rate| rate.cache_write_by_lifetime.is_some())
            || self
                .messages_by_service
                .iter()
                .flatten()
                .any(|v| v.cache_write_by_lifetime.is_some())
    }

    pub(in crate::orchestration) fn valid_service_rates(&self, signed: bool, max: u128) -> bool {
        if !self.valid_responses(signed, max) {
            return false;
        }
        let Some(rows) = &self.messages_by_service else {
            return true;
        };
        let mut seen = BTreeSet::new();
        signed
            && (1..=6).contains(&rows.len())
            && rows.iter().all(|r| {
                seen.insert((r.service_tier, r.speed))
                    && r.input_nano_per_token <= max
                    && r.output_nano_per_token <= max
                    && r.cache_read_nano_per_token <= max
                    && match (r.cache_write_nano_per_token, r.cache_write_by_lifetime) {
                        (Some(n), None) => n <= max,
                        (None, Some(pair)) => {
                            pair.five_minute_nano_per_token <= max
                                && pair.one_hour_nano_per_token <= max
                        }
                        _ => false,
                    }
            })
    }

    pub(in crate::orchestration) fn for_service(&self, profile: Profile) -> Option<Cow<'_, Self>> {
        // The log alone cannot prove the actual Responses service tier.
        if self.responses_by_service.is_some() {
            return None;
        }
        let Some(rows) = &self.messages_by_service else {
            // Historical observations and ordinary traffic retain flat prices.
            // They do not authorize pricing a known premium, batch or conflict.
            return (matches!(profile.tier, None | Some(1))
                && matches!(profile.speed, None | Some(1)))
            .then_some(Cow::Borrowed(self));
        };
        let tier = match profile.tier? {
            1 => ServiceTier::Standard,
            2 => ServiceTier::Priority,
            3 => ServiceTier::Batch,
            _ => return None,
        };
        let speed = match profile.speed? {
            1 => Speed::Standard,
            2 => Speed::Fast,
            _ => return None,
        };
        let row = rows
            .iter()
            .find(|r| r.service_tier == tier && r.speed == speed)?;
        Some(Cow::Owned(Self {
            model_id: self.model_id.clone(),
            pricing_version: self.pricing_version.clone(),
            currency: self.currency.clone(),
            input_nano_per_token: row.input_nano_per_token,
            output_nano_per_token: row.output_nano_per_token,
            cache_read_nano_per_token: Some(row.cache_read_nano_per_token),
            cache_write_nano_per_token: row.cache_write_nano_per_token,
            cache_write_by_lifetime: row.cache_write_by_lifetime,
            messages_by_service: None,
            responses_by_service: None,
        }))
    }
}
