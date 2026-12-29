//! Read one page using an existing worker lease. Neither root selection nor
//! traversal flags are part of this command. Pages require fresh requests.
use serde_json::{Value, json};
use std::collections::HashSet;

fn hex(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn name(s: &str) -> bool {
    !s.is_empty() && s.len()<=255 && s.trim()==s
    && !s.starts_with('.') && !s.ends_with('.') && !s.contains(['/','\\',':'])
    && !s.chars().any(|c|c.is_control()||matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}

fn safe_path(s: &str) -> bool {
    s == "." || (s.len() <= 1024 && s.split('/').all(name))
}

pub(super) fn parse(args: &[String]) -> Result<(&'static str, Value), (&'static str, String)> {
    let invalid = || {
        ("cli.invalidDirectoryRequest","Use --path with a worktree-relative directory or . and the matching --offset and --review for later pages.".to_owned())
    };
    let [prefix, command, flags @ ..] = args else {
        return Err(invalid());
    };
    if prefix != "orchestration" || command != "file-list" {
        return Err(invalid());
    }
    let mut seen = HashSet::new();
    let mut it = flags.iter();
    let mut params = json!({"action":"fs.list"});
    while let Some(flag) = it.next() {
        if !seen.insert(flag.as_str()) {
            return Err(invalid());
        }
        if matches!(flag.as_str(), "--json" | "--lease-stdin" | "--full") {
            continue;
        }
        let value = it
            .next()
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .ok_or_else(invalid)?;
        match flag.as_str() {
            "--path" if safe_path(value) => params["path"] = json!(value),
            "--offset" => {
                let n = value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| {
                        (32..1024).contains(n) && n.is_multiple_of(32) && n.to_string() == *value
                    })
                    .ok_or_else(invalid)?;
                params["offset"] = json!(n);
            }
            "--review" if hex(value) => params["review"] = json!(value),
            "--request-id" | "--profile-dir" => {}
            _ => return Err(invalid()),
        }
    }
    if !seen.contains("--path")
        || !seen.contains("--lease-stdin")
        || seen.contains("--offset") != seen.contains("--review")
        || super::receipt::request_id(args).is_none()
    {
        return Err(invalid());
    }
    Ok(("domain.execute", params))
}

fn exact(body: &Value, n: usize) -> bool {
    body.as_object().is_some_and(|map| map.len() == n)
}

pub(super) fn valid(params: &Value, reply: &Value, id: &str) -> bool {
    let body = &reply["result"];
    let offset = params["offset"].as_u64().unwrap_or(0);
    if !exact(reply, 4)
        || reply["ok"] != true
        || reply["requestId"] != id
        || !reply["seq"]
            .as_str()
            .is_some_and(|v| v.parse::<u64>().is_ok())
        || !exact(body, 9)
        || body["action"] != "fs.list"
        || body["path"] != params["path"]
        || body["offset"] != offset
        || !body["review"].as_str().is_some_and(hex)
        || (offset != 0 && body["review"] != params["review"])
        || !["runId", "taskId", "dispatchId"].iter().all(|k| {
            body[*k].as_str().is_some_and(|v| {
                !v.is_empty()
                    && v.len() <= 128
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        })
    {
        return false;
    }
    let Some(rows) = body["entries"].as_array() else {
        return false;
    };
    if rows.len() > 32
        || (rows.is_empty() && offset != 0)
        || body.get("nextOffset").is_none_or(|next| {
            !next.is_null() && (rows.len() != 32 || offset + 32 >= 1024 || next != offset + 32)
        })
    {
        return false;
    }
    let mut last = "";
    for row in rows {
        let Some(leaf) = row["name"].as_str() else {
            return false;
        };
        if !exact(row, 2)
            || !name(leaf)
            || leaf <= last
            || !matches!(row["kind"].as_str(), Some("directory" | "regular-file"))
        {
            return false;
        }
        last = leaf;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r269_directory_pages_require_a_live_lease_and_a_matching_offset_review_pair() {
        let parse_args = |args: &str| {
            parse(
                &format!("orchestration file-list {args}")
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            )
        };
        let hash = "a".repeat(64);
        for bad in [
            "--path .",
            "--path . --lease-stdin --retry-request id",
            "--lease-stdin --path ..",
            "--lease-stdin --path /tmp",
            "--lease-stdin --path . --path docs",
            "--lease-stdin --path docs --offset 32",
            "--lease-stdin --path docs --review invalid",
            "--lease-stdin --path docs --recursive",
        ] {
            assert!(parse_args(bad).is_err());
        }
        assert_eq!(
            parse_args("--lease-stdin --path .").unwrap().1,
            json!({"action":"fs.list","path":"."})
        );
        let args = format!("--path docs --lease-stdin --json --offset 32 --review {hash}");
        let (cmd, params) = parse_args(&args).unwrap();
        assert_eq!(cmd, "domain.execute");
        assert_eq!(
            params,
            json!({"action":"fs.list","path":"docs","offset":32,"review":hash})
        );
        let mut reply = json!({"ok":true,"requestId":"r","seq":"4","result":{
            "runId":"run-a","taskId":"task-a","dispatchId":"d-a","action":"fs.list","path":"docs",
            "offset":32,"review":hash,"nextOffset":null,"entries":[{"kind":"directory","name":"Examples"},{"kind":"regular-file","name":"report.md"}]
        }});
        assert!(valid(&params, &reply, "r"));
        assert!(!valid(&params, &reply, "other"));
        for (k, v) in [
            ("path", json!(".")),
            ("offset", json!(0)),
            ("nextOffset", json!(64)),
            ("review", json!("b".repeat(64))),
            ("body", json!("untrusted")),
        ] {
            let mut altered = reply.clone();
            altered["result"][k] = v;
            assert!(!valid(&params, &altered, "r"));
        }
        for leaf in [
            "Examples",
            "/abs",
            "../../file",
            "other\u{202e}x",
            ".private",
            "A",
        ] {
            reply["result"]["entries"][1]["name"] = json!(leaf);
            assert!(!valid(&params, &reply, "r"));
        }
    }
}
