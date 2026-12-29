//! An explicitly approved coordinator can ask about one original child.
//! This is a fresh read. It cannot replay or create the child.
use super::*;

pub(super) type Read<'a> = dyn FnMut(StatusArguments) -> Option<Value> + 'a;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct StatusArguments {
    task_id: String,
    idempotency_key: String,
}

const ID: &str = "^task-[0-9a-f]{32}$";

pub(super) fn tool(structured: bool) -> Value {
    let mut meta = json!({"name":"delegate_status",
        "description":"Check the current state of one direct child created in this dispatch. Use its taskId and original idempotencyKey. Only a finished outcome confirms completion.",
        "inputSchema":{"type":"object","properties":{
            "taskId":{"type":"string","pattern":ID},"idempotencyKey":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"}},
            "required":["taskId","idempotencyKey"],"additionalProperties":false}});
    if structured {
        meta["outputSchema"] = json!({"type":"object","properties":{
            "taskId":{"type":"string","pattern":ID},
            "state":{"type":"string","enum":["queued","starting","running","waiting","stopping","fenced","finished"]},
            "attempt":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "outcome":{"type":"string","enum":["pending","succeeded","failed","cancelled","unknown"]}},
            "required":["taskId","state","attempt","outcome"],"additionalProperties":false});
    }
    meta
}

fn parse(params: &Value) -> Option<StatusArguments> {
    if params["name"] != "delegate_status"
        || params
            .as_object()?
            .keys()
            .any(|key| !matches!(key.as_str(), "name" | "arguments" | "_meta"))
    {
        return None;
    }
    let args: StatusArguments = serde_json::from_value(params["arguments"].clone()).ok()?;
    let id = args.task_id.strip_prefix("task-")?;
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || !(1..=64).contains(&args.idempotency_key.len())
        || !args
            .idempotency_key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return None;
    }
    Some(args)
}

impl StatusArguments {
    fn request(self, binding: &Binding) -> (String, Value) {
        let creation = sha256_hex(&format!(
            "delegate-task/v1/{}/{}",
            binding.dispatch, self.idempotency_key
        ));
        let request = sha256_hex(&format!(
            "delegate-status/v1/{}/{}",
            binding.dispatch,
            uuid::Uuid::new_v4()
        ));
        (
            request,
            json!({"action":"delegate.status","runId":binding.run,"parentTaskId":binding.parent,
            "taskId":self.task_id,"creationId":creation}),
        )
    }
}

pub(super) fn query(client: &Client, args: StatusArguments) -> Option<Value> {
    let (id, data) = args.request(&client.bound);
    client.query(id, data)
}

fn valid(task: &str, row: &Value) -> bool {
    if row.as_object().is_none_or(|o| o.len() != 4) || row["taskId"] != task {
        return false;
    }
    let Some(attempt) = row["attempt"]
        .as_u64()
        .filter(|n| *n <= u64::from(u32::MAX))
    else {
        return false;
    };
    match (row["state"].as_str(), row["outcome"].as_str()) {
        (Some("queued"), Some("pending")) | (Some("finished"), Some("cancelled")) => true,
        (Some("starting" | "running" | "waiting" | "stopping"), Some("pending"))
        | (Some("finished"), Some("succeeded" | "failed"))
        | (Some("fenced"), Some("unknown")) => attempt > 0,
        _ => false,
    }
}

pub(super) fn call(
    params: &Value,
    structured: bool,
    reader: Option<&mut Read<'_>>,
) -> Result<Value, i32> {
    let reader = reader.ok_or(-32602)?;
    let args = parse(params).ok_or(-32602)?;
    let id = args.task_id.clone();
    let Some(result) = reader(args).filter(|v| valid(&id, v)) else {
        return Ok(
            json!({"isError":true,"content":[{"type":"text","text":"Child status is unavailable. No task was created."}]}),
        );
    };
    let mut answer = json!({"isError":false,"content":[{"type":"text","text":result.to_string()}]});
    if structured {
        answer["structuredContent"] = result;
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "delegate_progress_tests.rs"]
mod tests;
