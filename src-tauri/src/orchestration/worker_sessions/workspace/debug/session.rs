//! One preapproved debug sequence. Resolve frame and local references
//! afresh after each stop. Do not return anything from an earlier stop if
//! any later observation or the authenticated process exit is missing.
use super::{program::Sample, transport::Client};
use crate::orchestration::worker_sessions::Failure::{self, Failed};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};

type Result<T> = std::result::Result<T, Failure>;
const SOURCE: &str = "/review/source.c";

fn positive(value: &Value) -> Result<u32> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0 && *n <= i32::MAX as u32)
        .ok_or(Failed)
}

fn stop(event: &Value, reason: &str, expected: Option<u32>) -> Result<u32> {
    let tid = positive(&event["threadId"])?;
    if event["reason"] != reason
        || event["allThreadsStopped"] != true
        || expected.is_some_and(|n| n != tid)
    {
        return Err(Failed);
    }
    Ok(tid)
}

fn point(record: &Value, line: u32) -> bool {
    record["source"]["path"] == SOURCE
        && record["source"]["name"] == "source.c"
        && record["source"].get("sourceReference").is_none()
        && record["line"] == line
}

fn value(item: &Value, key: &str) -> Result<i32> {
    if item["type"] != "int"
        || item["variablesReference"] != 0
        || item
            .get("memoryReference")
            .is_some_and(|raw| !raw.is_string())
    {
        return Err(Failed);
    }
    let text = item[key].as_str().filter(|s| s.len() <= 11).ok_or(Failed)?;
    let n = text.parse::<i32>().map_err(|_| Failed)?;
    if text != n.to_string() {
        return Err(Failed);
    }
    Ok(n)
}

async fn inspect<R, W, F>(
    client: &mut Client<R, W, F>,
    thread: u32,
    line: u32,
    goal: &Sample,
) -> Result<i32>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Fn() -> Result<()>,
{
    let stack = client
        .call(
            "stackTrace",
            json!({"threadId":thread,"startFrame":0,"levels":1}),
        )
        .await?;
    let [frame] = stack["stackFrames"].as_array().ok_or(Failed)?.as_slice() else {
        return Err(Failed);
    };
    if frame["name"] != "main" || !point(frame, line) {
        return Err(Failed);
    }
    let frame_id = frame["id"]
        .as_u64()
        .filter(|n| *n <= i32::MAX as u64)
        .ok_or(Failed)?;
    let details = client.call("scopes", json!({"frameId":frame_id})).await?;
    let scopes = details["scopes"]
        .as_array()
        .filter(|s| s.len() <= 3)
        .ok_or(Failed)?;
    let mut choices = scopes.iter().filter(|s| s["presentationHint"] == "locals");
    let locals = choices.next().ok_or(Failed)?;
    if choices.next().is_some()
        || locals["expensive"] != false
        || locals["namedVariables"] != goal.count
    {
        return Err(Failed);
    }
    let reference = positive(&locals["variablesReference"])?;
    let response = client
        .call(
            "variables",
            json!({"variablesReference":reference,"start":0,"count":goal.count}),
        )
        .await?;
    let vars = response["variables"]
        .as_array()
        .filter(|v| v.len() == goal.count)
        .ok_or(Failed)?;
    let mut values = vars.iter().filter(|v| v["name"] == goal.name);
    let integer = value(values.next().ok_or(Failed)?, "value")?;
    if values.next().is_some() {
        return Err(Failed);
    }
    // Hover in GDB 15 additionally disallows calls and writes. This is
    // still a separately approved execution, never an arbitrary expression.
    let result = client
        .call(
            "evaluate",
            json!({"context":"hover","expression":goal.name,"frameId":frame_id}),
        )
        .await?;
    if integer != value(&result, "result")? {
        return Err(Failed);
    }
    Ok(integer)
}

#[cfg(test)]
pub(super) async fn trace<R, W, F>(
    read: R,
    write: W,
    goal: &Sample,
    current: F,
) -> Result<(i32, i32)>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Fn() -> Result<()>,
{
    let stops = trace_steps(read, write, goal, &[], current).await?;
    let [first, second] = stops.as_slice() else {
        return Err(Failed);
    };
    Ok((*first, *second))
}

pub(super) async fn trace_steps<R, W, F>(
    read: R,
    write: W,
    goal: &Sample,
    following: &[Sample],
    current: F,
) -> Result<Vec<i32>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Fn() -> Result<()>,
{
    if following.len() > 3 {
        return Err(Failed);
    }
    let mut prior = goal;
    for step in following {
        if step.line != prior.next
            || step.next != step.line.saturating_add(1)
            || step.name != goal.name
            || step.count != goal.count
            || step.prior != prior.after
        {
            return Err(Failed);
        }
        prior = step;
    }
    // Five setup commands, four per stop, one next per step and disconnect.
    let mut client = Client::new(read, write, current, 15 + 5 * following.len() as u32);
    let (caps, _) = client
        .wait(
            "initialize",
            json!({
                "adapterID":"gdb","clientID":"taomni","linesStartAt1":true,"columnsStartAt1":true,
                "pathFormat":"path","supportsVariableType":true,"supportsVariablePaging":true,
                "supportsRunInTerminalRequest":false,"supportsMemoryReferences":false
            }),
            "initialized",
        )
        .await?;
    if caps["supportsConfigurationDoneRequest"] != true
        || caps["supportsEvaluateForHovers"] != true
        || caps["supportTerminateDebuggee"] != true
    {
        return Err(Failed);
    }
    // The pinned GDB 15 DAP launches immediately. Complete its initial
    // configuration before requesting the temporary stop in main.
    client.call("configurationDone", json!({})).await?;
    let (_, entry) = client
        .wait(
            "launch",
            json!({
                "program":"/tmp/approved-c","cwd":"/review","env":{},"args":[],
                "stopAtBeginningOfMainSubprogram":true
            }),
            "stopped",
        )
        .await?;
    let thread = stop(&entry, "breakpoint", None)?;
    let reply = client
        .call(
            "setBreakpoints",
            json!({
                "source":{"path":SOURCE},"breakpoints":[{"line":goal.line}],"sourceModified":false
            }),
        )
        .await?;
    let [bp] = reply["breakpoints"].as_array().ok_or(Failed)?.as_slice() else {
        return Err(Failed);
    };
    if bp["verified"] != true || !point(bp, goal.line) {
        return Err(Failed);
    }
    let number = positive(&bp["id"])?;
    let (_, hit) = client
        .wait("continue", json!({"threadId":thread}), "stopped")
        .await?;
    stop(&hit, "breakpoint", Some(thread))?;
    if hit["hitBreakpointIds"] != json!([number]) {
        return Err(Failed);
    }
    let before = inspect(&mut client, thread, goal.line, goal).await?;
    if before != goal.prior {
        return Err(Failed);
    }
    let mut values = vec![before];
    for next in std::iter::once(goal).chain(following) {
        if values.last() != Some(&next.prior) {
            return Err(Failed);
        }
        let (_, stepped) = client
            .wait(
                "next",
                json!({"threadId":thread,"granularity":"statement"}),
                "stopped",
            )
            .await?;
        stop(&stepped, "step", Some(thread))?;
        if stepped
            .get("hitBreakpointIds")
            .is_some_and(|ids| ids != &json!([]))
        {
            return Err(Failed);
        }
        let after = inspect(&mut client, thread, next.next, next).await?;
        if after != next.after {
            return Err(Failed);
        }
        values.push(after);
    }
    client.close().await?;
    Ok(values)
}
