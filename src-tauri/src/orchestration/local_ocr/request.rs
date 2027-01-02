//! Bind file commands to their original subscription. A display selection
//! already owns a subscription in its screen ticket. Keep the two exclusive.
use super::{OrchestrationService, Result, region};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    pub(super) generation: String,
    pub(super) context: String,
    // PNG callers repeat the original subscription on every request.
    // Screen capture already names its owner in the screens command.
    #[serde(default, deserialize_with = "explicit_subscription")]
    pub(super) subscription: Option<String>,
    pub(super) command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Command {
    Choose {},
    Screens {
        subscription: String,
    },
    Capture {
        review: String,
        display: String,
        region: region::Rect,
        confirmed: bool,
    },
    RecognizeRegion {
        review: String,
        digest: String,
        confirmed: bool,
    },
    Pixels {
        review: String,
        confirmed: bool,
    },
    Check {
        review: String,
    },
    Reveal {
        review: String,
    },
    Clear {},
}

pub(super) fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id)
}

fn explicit_subscription<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    let id = String::deserialize(d)?;
    if id.is_empty() || id.len() > 64 || id.trim() != id {
        return Err(serde::de::Error::custom("invalid owner subscription"));
    }
    Ok(Some(id))
}

pub(super) enum Source {
    Png {
        subscription: String,
        operation: String,
    },
    Region(region::Ticket),
}

impl Source {
    pub(super) fn subscription(&self) -> &str {
        match self {
            Self::Png { subscription, .. } => subscription,
            Self::Region(ticket) => &ticket.subscription,
        }
    }

    pub(super) fn with_owner<T>(
        &self,
        owner: &OrchestrationService,
        epoch: u64,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        match self {
            Self::Png { subscription, .. } => {
                owner.with_png_subscription(subscription, epoch, action)
            }
            Self::Region(ticket) => owner.with_owner_subscription(&ticket.subscription, action),
        }
    }

    pub(super) fn accepts(&self, subscription: Option<&str>) -> bool {
        match self {
            Self::Png {
                subscription: expected,
                ..
            } => subscription == Some(expected.as_str()),
            Self::Region(_) => subscription.is_none(),
        }
    }

    pub(super) fn region(&self) -> Option<&region::Ticket> {
        match self {
            Self::Png { .. } => None,
            Self::Region(ticket) => Some(ticket),
        }
    }
}
