//! Bounded transport for code handoffs. The only private data here is the
//! source fingerprint, which stays in the local review and never in the mail.
use super::{
    handoff::{HandoffItem, OmittedRange},
    policy::SensitivityLabel,
    portable_source::Projection,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_RECENT: usize = 32;
const DEFAULT_TOKENS: usize = 16_000;
// Production IDs are always ho- followed by a simple UUID. The final check
// measures the actual ID again before storage and on every release.
const SIZED_ID: &str = "ho-00000000000000000000000000000000";

fn default_tokens() -> usize {
    DEFAULT_TOKENS
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Options {
    #[serde(default = "default_tokens")]
    pub budget_tokens: usize,
    pub include_summary: bool,
    pub include_recent: bool,
}

impl Options {
    pub(super) fn valid(&self) -> bool {
        (1_000..=64_000).contains(&self.budget_tokens)
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Report {
    fingerprint: String,
    pub earlier: u32,
    pub total_bytes: usize,
    pub omitted_ranges: Vec<OmittedRange>,
}

pub(super) fn envelope(id: &str, source: &str, payload: &Value) -> Value {
    let proof = &payload["review"];
    let selection = &proof["selection"];
    let mut body = json!({
        "handoffId":id,
        "sourceTaskId":source,
        "deliveryMode":"native",
        "deliveryState":"pending",
        "purpose":selection["purpose"],
        "untrustedData":true,
        "items":payload["selectedItems"]
    });
    if let Some(portable) = selection.get("portable") {
        let report = &proof["portable"];
        body["portable"] = json!({
            "budgetTokens":portable["budgetTokens"],
            "earlier":report["earlier"],
            "omittedCount":report["omittedRanges"].as_array().map(Vec::len)
        });
    }
    body
}

fn measure(
    id: &str,
    source: &str,
    options: &Options,
    report: &Report,
    items: &[HandoffItem],
) -> usize {
    let payload = json!({
        "review":{"selection":{"purpose":"review","portable":options},"portable":report},
        "selectedItems":items
    });
    envelope(id, source, &payload).to_string().len()
}

fn recent_item(item: &HandoffItem, index: usize) -> bool {
    item.item_id == format!("recent{index}")
        && item.kind == "message"
        && item.priority == 1
        && item.content.strip_prefix("reviewSent:").is_some_and(|s| {
            (1..=6).contains(&s.len())
                && !s.starts_with('0')
                && s.bytes().all(|b| b.is_ascii_digit())
        })
}

fn permitted(options: &Options, report: &Report, items: &[HandoffItem]) -> bool {
    let required = if options.include_summary { 3 } else { 2 };
    if !options.valid()
        || !(required..=required + MAX_RECENT).contains(&items.len())
        || report.fingerprint.len() != 64
        || !report
            .fingerprint
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        || items.iter().any(|i| i.label != SensitivityLabel::Internal)
    {
        return false;
    }
    let is = |i: usize, id: &str, kind: &str, priority: u8| {
        items[i].item_id == id && items[i].kind == kind && items[i].priority == priority
    };
    let recent = &items[required..];
    let omitted = &report.omitted_ranges;
    let count = recent.len() + omitted.len();
    is(0, "task", "task", 4)
        && items[0].content == "implementToVerify"
        && is(1, "decision", "decision", 3)
        && matches!(
            items[1].content.as_str(),
            "planReadApproved" | "planChangeApproved"
        )
        && (!options.include_summary
            || (is(2, "summary", "summary", 2) && items[2].content == "artifactPreserved"))
        && count <= MAX_RECENT
        && (report.earlier == 0 || count == MAX_RECENT)
        && (options.include_recent || count == 0)
        && recent
            .iter()
            .enumerate()
            .all(|(i, item)| recent_item(item, i + 1))
        && omitted.iter().enumerate().all(|(i, entry)| {
            entry.item_id == format!("recent{}", recent.len() + i + 1)
                && entry.reason == "budget_exceeded"
                && (12..=17).contains(&entry.original_bytes)
        })
}

/// No target tokenizer is available to the local inbox. Cap the entire
/// serialized UTF-8 body at one byte per requested token. This is a local
/// transport limit, never a vendor usage measurement or an outbound grant.
pub(super) fn pack(
    source: &str,
    options: &Options,
    projection: Projection,
) -> Option<(Vec<HandoffItem>, Report)> {
    let mut items = vec![projection.task, projection.decision];
    if options.include_summary {
        items.push(projection.summary?);
    }
    let mandatory = items.len();
    let mut report = Report {
        fingerprint: projection.fingerprint,
        earlier: 0,
        total_bytes: 0,
        omitted_ranges: Vec::new(),
    };
    if options.include_recent {
        items.extend(projection.recent);
        report.earlier = projection.earlier;
    }
    if !permitted(options, &report, &items) {
        return None;
    }
    // Remove the oldest batch first. Re-measure the exact metadata as well,
    // including transitions from single to double digit omission counts.
    loop {
        report.total_bytes = measure(SIZED_ID, source, options, &report, &items);
        if report.total_bytes <= options.budget_tokens {
            return Some((items, report));
        }
        if items.len() == mandatory {
            return None;
        }
        let item = items.pop()?;
        report.omitted_ranges.insert(
            0,
            OmittedRange {
                item_id: item.item_id,
                reason: "budget_exceeded".into(),
                original_bytes: item.content.len(),
            },
        );
    }
}

pub(super) fn checked_report(
    id: &str,
    source: &str,
    proof: &Value,
    items: &[HandoffItem],
) -> Option<Report> {
    let selection = &proof["selection"];
    let options: Options = serde_json::from_value(selection["portable"].clone()).ok()?;
    let report: Report = serde_json::from_value(proof["portable"].clone()).ok()?;
    if selection["portable"] != json!(options)
        || selection["fields"] != json!([])
        || selection["purpose"] != "review"
        || selection["targetDispatch"]
            .as_str()
            .is_none_or(|s| s.is_empty() || s == "new")
        || proof["targetAgent"] != "Codex"
        || proof["sourceState"] != "completed"
        || proof.get("sourceRead").is_some()
        || !permitted(&options, &report, items)
        || report.total_bytes > options.budget_tokens
        || report.total_bytes != measure(id, source, &options, &report, items)
    {
        return None;
    }
    Some(report)
}

/// Cross-check the independent storage columns instead of trusting an
/// unsigned budget or omission list when confirming or releasing a review.
pub(super) fn matches_storage(
    store: &super::store::OrchestrationStore,
    id: &str,
    source: &str,
    proof: &Value,
    items: &[HandoffItem],
) -> bool {
    let Ok((budget, omitted)) = store.conn.query_row(
        "SELECT budget_bytes,omitted_ranges_json FROM handoffs WHERE id=?1",
        [id],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ) else {
        return false;
    };
    match proof["selection"].get("portable") {
        None => proof.get("portable").is_none() && budget == 256 && omitted == "[]",
        Some(options) => {
            options["budgetTokens"].as_i64() == Some(budget)
                && checked_report(id, source, proof, items).is_some_and(|report| {
                    serde_json::from_str::<Value>(&omitted).ok()
                        == Some(json!(report.omitted_ranges))
                })
        }
    }
}

#[cfg(test)]
#[path = "portable_handoff_tests.rs"]
mod tests;
