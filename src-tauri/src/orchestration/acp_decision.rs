//! The Linux background and offline protocols have disjoint required
//! fields. Parse both strictly before deciding which authority to check.
use super::{control, output_review};
use crate::orchestration::{
    contract::OrchestrationError, provider_private::unavailable,
    service_client::OrchestrationClient,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Decision {
    Background(control::Request),
    Offline(output_review::Request),
}

pub(crate) async fn execute(
    client: &OrchestrationClient,
    window: tauri::WebviewWindow,
    request: Decision,
) -> Result<Value, OrchestrationError> {
    match request {
        Decision::Background(request) => control::execute(client, window.label(), request).await,
        Decision::Offline(request) => {
            let client = client.clone();
            let epoch = client
                .service()
                .capture_request_epoch("orchestration_acp_background")?;
            tauri::async_runtime::spawn_blocking(move || {
                output_review::execute(&client, &window, epoch, request)
            })
            .await
            .map_err(|_| unavailable())?
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn r941_control_decisions_never_accept_an_offline_answer_or_vice_versa() {
        let background = json!({
            "generation":"profile", "taskId":"task", "dispatchId":"dispatch", "foreground":true
        });
        let offline = json!({
            "generation":"profile", "runId":"run", "taskId":"task", "dispatchId":"dispatch",
            "peerRef":"1".repeat(64), "revision":"2", "action":{"type":"readText"}
        });
        let decode = serde_json::from_value::<Decision>;
        assert!(matches!(
            decode(background.clone()),
            Ok(Decision::Background(_))
        ));
        assert!(matches!(decode(offline.clone()), Ok(Decision::Offline(_))));
        for name in ["answer", "foreground", "args", "path"] {
            let mut mixed = offline.clone();
            mixed[name] = Value::Null;
            assert!(decode(mixed).is_err());
        }
        for name in ["runId", "revision", "peerRef", "action"] {
            let mut mixed = background.clone();
            mixed[name] = offline[name].clone();
            assert!(decode(mixed).is_err());
            let mut incomplete = offline.clone();
            incomplete.as_object_mut().unwrap().remove(name);
            assert!(decode(incomplete).is_err());
        }
    }
}
