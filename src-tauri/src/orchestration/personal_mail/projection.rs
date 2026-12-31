//! The user authorizes a literal, local lookup. Do not forward wire records,
//! scores, correspondence, identifiers, links or unreviewed HTML to the UI.
use super::{Result, denied};
use crate::{
    orchestration::{executor::EphemeralSecretFilter, search_projection::restricted},
    plugin::agent_mail::Read,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use taomni_mail_api::{contact_history::MailContactSuggestion, message::MailMessageHeader};
use zeroize::Zeroizing;

pub(super) fn single_line(value: &str, max: usize, filter: &EphemeralSecretFilter) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.trim() == value
        && !value.chars().any(char::is_control)
        && !value.contains(['<', '>', '\u{061c}', '\u{feff}', '\u{2028}', '\u{2029}'])
        && !value
            .chars()
            .any(|c| matches!(c,'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'))
        && !value.contains("://")
        && !restricted(value, filter)
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(super) enum Action {
    #[serde(rename = "contacts.search")]
    Contacts,
    #[serde(rename = "mail.search")]
    Subjects,
    #[serde(skip)]
    Candidates,
    #[serde(skip)]
    Message,
    #[serde(skip)]
    AttachmentHeaders,
    #[serde(skip)]
    AttachmentMetadata,
    #[serde(skip)]
    Calendar,
    #[serde(skip)]
    Draft,
    #[serde(skip)]
    DeviceList,
    #[serde(skip)]
    DeviceAvailability,
    #[serde(skip)]
    DeviceCreate,
    #[serde(skip)]
    DeviceRemove,
}

impl Action {
    pub(super) fn device(self) -> bool {
        matches!(
            self,
            Self::DeviceCreate | Self::DeviceList | Self::DeviceAvailability | Self::DeviceRemove
        )
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Contacts => "contacts.search",
            Self::Subjects | Self::Candidates | Self::AttachmentHeaders => "mail.search",
            Self::Message | Self::AttachmentMetadata => "mail.read",
            Self::Calendar => "calendar.list",
            Self::Draft => "mail.draft",
            Self::DeviceList | Self::DeviceAvailability => "calendar.list",
            Self::DeviceCreate => "calendar.create",
            Self::DeviceRemove => "calendar.local.remove",
        }
    }
    pub(super) fn methods(self) -> &'static [&'static str] {
        match self {
            Self::Contacts => &["mail_search_contacts"],
            Self::Subjects => &["mail_list_cached_messages"],
            Self::Candidates | Self::AttachmentHeaders | Self::AttachmentMetadata => {
                &["mail_list_cached_messages", "mail_list_cached_folders"]
            }
            Self::Calendar => &[taomni_mail_api::CALDAV_AGENDA],
            Self::Draft => &[taomni_mail_api::LOCAL_DRAFTS],
            Self::DeviceCreate
            | Self::DeviceList
            | Self::DeviceAvailability
            | Self::DeviceRemove => &[taomni_mail_api::local_calendar::METHOD],
            Self::Message => &[
                "mail_list_cached_messages",
                "mail_list_cached_folders",
                "mail_get_cached_body",
            ],
        }
    }
}

fn valid_folder(name: &str, filter: &EphemeralSecretFilter) -> bool {
    single_line(name, 128, filter)
        && !name.contains(['*', '%', '\\'])
        && !name.split('/').any(|s| matches!(s, "" | "." | ".."))
}

pub(super) struct Search {
    pub action: Action,
    pub query: Zeroizing<String>,
    folder: Option<Zeroizing<String>>,
}

impl Search {
    pub(super) fn recent(folder: String, epoch: u64) -> Result<Self> {
        let filter = EphemeralSecretFilter::new(epoch, vec![]);
        if !valid_folder(&folder, &filter) {
            return Err(denied());
        }
        Ok(Self {
            action: Action::Candidates,
            query: Zeroizing::new(String::new()),
            folder: Some(Zeroizing::new(folder)),
        })
    }
    pub fn new(action: Action, query: String, folder: Option<String>, epoch: u64) -> Result<Self> {
        let query = Zeroizing::new(query);
        let folder = folder.map(Zeroizing::new);
        let filter = EphemeralSecretFilter::new(epoch, vec![]);
        if !single_line(&query, 256, &filter)
            || !(2..=64).contains(&query.chars().count())
            || query.contains(['%', '_', '*', '?', '\\'])
            || match (&action, &folder) {
                (Action::Contacts, None) => false,
                (Action::Subjects, Some(name)) => !valid_folder(name, &filter),
                _ => true,
            }
        {
            return Err(denied());
        }
        Ok(Self {
            action,
            query,
            folder,
        })
    }
    pub fn read(&self) -> Read<'_> {
        match &self.folder {
            Some(folder) => Read::Subjects(folder),
            None => Read::Contacts(&self.query),
        }
    }
    pub fn folder(&self) -> Option<&str> {
        self.folder.as_ref().map(|s| s.as_str())
    }
    pub fn project(&self, account: &str, reply: Value, epoch: u64) -> Result<Value> {
        let needle = Zeroizing::new(self.query.to_lowercase());
        let filter = EphemeralSecretFilter::new(epoch, vec![]);
        match self.folder() {
            Some(folder) => subjects(account, folder, &needle, reply, &filter),
            None => contacts(&needle, reply, &filter),
        }
    }
}

pub(super) fn address(value: &str, filter: &EphemeralSecretFilter) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    single_line(value, 254, filter)
        && !local.is_empty()
        && local.len() <= 64
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'+'))
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn contacts(needle: &str, reply: Value, filter: &EphemeralSecretFilter) -> Result<Value> {
    if !reply.as_array().is_some_and(|rows| rows.len() <= 9) {
        return Err(denied());
    }
    let contacts: Vec<MailContactSuggestion> =
        serde_json::from_value(reply).map_err(|_| denied())?;
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let mut limited = contacts.len() > 8;
    for contact in contacts.into_iter().take(8) {
        if !matches!(contact.source.as_str(), "addressBook" | "sent" | "history")
            || !seen.insert(contact.email.to_lowercase())
        {
            return Err(denied());
        }
        if !address(&contact.email, filter)
            || contact
                .name
                .as_ref()
                .is_some_and(|s| !single_line(s, 192, filter))
            || !(contact.email.to_lowercase().contains(needle)
                || contact
                    .name
                    .as_ref()
                    .is_some_and(|s| s.to_lowercase().contains(needle)))
        {
            limited = true;
            continue;
        }
        items.push(json!({"name":contact.name,"email":contact.email}));
    }
    Ok(json!({"items":items,"limited":limited}))
}

fn subjects(
    account: &str,
    folder: &str,
    needle: &str,
    reply: Value,
    filter: &EphemeralSecretFilter,
) -> Result<Value> {
    if !reply.as_array().is_some_and(|rows| rows.len() <= 33) {
        return Err(denied());
    }
    let messages: Vec<MailMessageHeader> = serde_json::from_value(reply).map_err(|_| denied())?;
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let mut previous = None;
    let mut limited = messages.len() > 32;
    for (position, message) in messages.into_iter().enumerate() {
        let key = (message.date_ts.unwrap_or_default(), message.uid);
        if message.account_id != account
            || message.folder != folder
            || message.uid == 0
            || !seen.insert(message.uid)
            || previous.is_some_and(|old| old <= key)
        {
            return Err(denied());
        }
        previous = Some(key);
        if position == 32
            || message
                .flags
                .iter()
                .any(|s| s.eq_ignore_ascii_case("\\Deleted"))
        {
            continue;
        }
        if !single_line(&message.subject, 512, filter) {
            limited = true;
            continue;
        }
        if message.subject.to_lowercase().contains(needle) {
            items.push(json!({"subject":message.subject}));
        }
    }
    Ok(json!({"items":items,"limited":limited}))
}
