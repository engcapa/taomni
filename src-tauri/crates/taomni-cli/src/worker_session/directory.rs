//! The scoped directory is independent from generic operation status. Each
//! page contains only two temporary IDs and their owner-assigned categories.
//! One exact pair can consume the one allowed name on this dispatch.
use super::{Value, json, public_name, public_names, size};
use std::collections::BTreeSet;

pub(super) const ACTION: &str = "session.read_public_directory";
pub(super) const VIEW: &str = "publicDevelopmentDirectory";
const LIST: &str = "session-directory-list";
const GET: &str = "session-directory-get";

pub(crate) fn supports(name: &str) -> bool {
    matches!(name, LIST | GET)
}

fn purpose(value: &str) -> bool {
    matches!(
        value,
        "frontend" | "api" | "docs" | "admin" | "preview" | "testing" | "monitoring" | "sandbox"
    )
}

pub(super) fn parse(
    name: &str,
    flags: &[String],
    args: &[String],
) -> Option<(&'static str, Value)> {
    let mut seen = BTreeSet::new();
    let mut iter = flags.iter().map(String::as_str);
    let (mut operation, mut after, mut entry, mut role) = (None, None, None, None);
    while let Some(key) = iter.next() {
        if !seen.insert(key) {
            return None;
        }
        match key {
            "--json" | "--lease-stdin" => (),
            "--request-id" | "--profile-dir" => {
                iter.next()
                    .filter(|text| !text.is_empty() && !text.starts_with("--"))?;
            }
            "--operation-id" => {
                operation = Some(iter.next().filter(|value| public_names::id(value))?)
            }
            "--after" if name == LIST => {
                after = Some(iter.next().filter(|value| public_names::id(value))?)
            }
            "--entry" if name == GET => {
                entry = Some(iter.next().filter(|value| public_names::id(value))?)
            }
            "--purpose" if name == GET => role = Some(iter.next().filter(|value| purpose(value))?),
            _ => return None,
        }
    }
    if !seen.contains("--json")
        || !seen.contains("--lease-stdin")
        || crate::receipt::request_id(args)?.1
    {
        return None;
    }
    let id = operation?;
    if Some(id) == entry || Some(id) == after {
        return None;
    }
    let request = match name {
        LIST => {
            let mut body = json!({"action":"session.list","operationId":id,"view":VIEW});
            if let Some(cursor) = after {
                body["after"] = json!(cursor);
            }
            body
        }
        GET => {
            let entry = entry?;
            let purpose = role?;
            json!({"action":"session.get","operationId":id,"view":VIEW,"entry":entry,"purpose":purpose})
        }
        _ => return None,
    };
    Some(("domain.execute", request))
}

fn insert_id<'a>(seen: &mut BTreeSet<&'a str>, item: &'a Value) -> bool {
    item.as_str()
        .is_some_and(|id| public_names::id(id) && seen.insert(id))
}

fn valid_page(expected: &Value, body: &Value) -> bool {
    let mut ids = BTreeSet::new();
    let mut categories = BTreeSet::new();
    if !size(body, 6)
        || !insert_id(&mut ids, &expected["operationId"])
        || body.get("after").is_none()
        || body.get("nextCursor").is_none()
        || body["after"] != expected["after"]
    {
        return false;
    }
    let first = expected.get("after").is_none();
    if first {
        if !size(expected, 3) {
            return false;
        }
    } else if !size(expected, 4) || !insert_id(&mut ids, &expected["after"]) {
        return false;
    }
    let last = body["nextCursor"].is_null();
    if !last && !insert_id(&mut ids, &body["nextCursor"]) {
        return false;
    }
    let Some(rows) = body["items"].as_array() else {
        return false;
    };
    if rows.len() != 2 && !(last && !first && rows.len() == 1) {
        return false;
    }
    rows.iter().all(|row| {
        size(row, 2)
            && insert_id(&mut ids, &row["entry"])
            && row["purpose"]
                .as_str()
                .is_some_and(|value| purpose(value) && categories.insert(value))
    })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    if expected["view"] != VIEW
        || body["view"] != VIEW
        || body["action"] != ACTION
        || body["operationId"] != expected["operationId"]
    {
        return false;
    }
    match expected["action"].as_str() {
        Some("session.list") => valid_page(expected, body),
        Some("session.get") => {
            let profile = &body["profile"];
            size(expected, 5)
                && size(body, 6)
                && body["operationId"].as_str().is_some_and(public_names::id)
                && body["entry"] == expected["entry"]
                && body["entry"] != body["operationId"]
                && body["entry"].as_str().is_some_and(public_names::id)
                && body["purpose"] == expected["purpose"]
                && body["purpose"].as_str().is_some_and(purpose)
                && size(profile, 4)
                && profile["name"].as_str().is_some_and(public_name::name)
                && profile["protocol"] == "Browser"
                && profile["developmentOnly"] == true
                && profile["hasCredentials"] == false
        }
        _ => false,
    }
}

// A malformed or failed response cannot smuggle a partially approved
// profile through a diagnostics field. Preserve the CLI exit-code family.
pub(crate) fn failure(response: &Value, request: &str) -> (u8, Value) {
    let code = if response["ok"] == false && response["requestId"] == request {
        match response["error"]["code"]
            .as_str()
            .map(crate::error_exit_code)
        {
            Some(2) => "INVALID_INPUT",
            Some(3) => "SCOPE_DENIED",
            Some(4) => "CONFLICT",
            Some(5) => "RUNTIME_UNAVAILABLE",
            _ => "EFFECT_UNKNOWN",
        }
    } else {
        "EFFECT_UNKNOWN"
    };
    (
        crate::error_exit_code(code),
        json!({"ok":false,"requestId":request,
        "error":{"code":code,"messageKey":"cli.directoryUnavailable"}}),
    )
}

#[cfg(test)]
#[path = "directory_tests.rs"]
mod tests;
