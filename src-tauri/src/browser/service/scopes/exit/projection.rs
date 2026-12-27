use super::*;
pub(super) fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
/// The main shell gets its own editor decisions, and only an opaque label and
/// status for other physical windows. In particular no private child history,
/// tab title, local paths or leave URLs are returned to a regular window.
pub(super) fn prepare(rows: Vec<(bool, u64, Value)>) -> Result<BrowserApplyResult, BrowserError> {
    let (_, rev, mut out) = rows
        .iter()
        .find(|(main, _, _)| *main)
        .cloned()
        .ok_or_else(stale)?;
    let mut windows = vec![];
    let mut labels = HashSet::new();
    for (main, _, v) in &rows {
        if !main {
            for k in ["items", "dirty", "tabIds", "leave"] {
                for mut value in list(v, k).iter().cloned() {
                    if k == "items" && value.get("local").is_none() {
                        value["title"] = json!("");
                    }
                    if k == "leave"
                        && let Some(o) = value.as_object_mut()
                    {
                        o.remove("url");
                        o.insert("title".into(), json!(""));
                    }
                    out[k].as_array_mut().ok_or_else(stale)?.push(value);
                }
            }
            if v["destructive"] == true {
                out["destructive"] = json!(true);
            }
            if v["platformLeaveSupported"] == false {
                out["platformLeaveSupported"] = json!(false);
            }
            if v["leaveState"] == "unknown"
                || (v["leaveState"] == "blocked" && out["leaveState"] != "unknown")
            {
                out["leaveState"] = v["leaveState"].clone();
            }
        }
        for w in list(v, "exitWindows") {
            let label = w["window"].as_str().ok_or_else(stale)?;
            if label == MAIN_WINDOW {
                if *main {
                    windows.push(w.clone());
                }
                continue;
            }
            if !labels.insert(label.to_owned()) {
                return Err(stale());
            }
            windows.push(json!({"window":label,"status":w["status"],"hasLease":w["hasLease"],"groupId":"","tabIds":[],"localTabs":[]}));
        }
    }
    out["exitWindows"] = json!(windows);
    Ok(BrowserApplyResult::with_result(rev, out))
}
