//! Trusted Linux-only acceptance. Supply a private standalone binary matching
//! an independently verified deployment pin. No npm, network, login or model.
use super::*;
use crate::orchestration::{contract::ORCHESTRATION_PROTOCOL_V1, store::now_ms};

#[test]
#[ignore = "trusted Linux x64 bwrap runner and preverified native Cline 3.0.65"]
fn native_agent_cline_acp_1196_exact_offline_session_and_exit() {
    let root = tests::private_dir();
    let service = OrchestrationService::open_persistent(root.path(), "dedicated-qa").unwrap();
    let principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let snap = service.subscribe("main").unwrap();
    assert!(
        snap.capabilities
            .iter()
            .any(|s| s == "provider.clineAcpProbe")
    );
    let mut request = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: Uuid::new_v4().to_string(),
        command: "platform.probe".into(),
        params: json!({"generation":snap.generation,"subscriptionId":snap.subscription_id,
            "operationId":Uuid::new_v4().to_string(),"clineAcp":{"action":"review"}}),
    };
    let inspect = service.execute(&principal, request.clone());
    assert!(inspect.ok);
    let response = inspect.result.unwrap();
    assert_eq!(response["status"], "review");
    let review = &response["review"];
    assert_eq!(review["version"], program::RELEASE);
    let pin = program::Pin::parse(&std::env::var(program::ENV).unwrap()).unwrap();
    assert_eq!(review["sha256"], pin.sha256);
    assert!(!response.to_string().contains(&pin.executable));
    request.params["clineAcp"] = json!({
        "action":"open","reviewId":review["reviewId"],"programRef":review["programRef"],
        "approved":true,"checkPlan":true
    });
    request.request_id = Uuid::new_v4().to_string();
    let result = service.execute(&principal, request.clone());
    assert!(result.ok);
    let value = result.result.unwrap();
    assert_eq!(value["status"], "completed");
    let receipt = &value["receipt"];
    assert_eq!(receipt["reviewId"], review["reviewId"]);
    assert_eq!(receipt["programRef"], review["programRef"]);
    let proof = &receipt["observation"];
    assert_eq!(proof["exit"], "clean");
    assert_eq!(proof["stage"], "opened");
    assert!(proof["loadSession"].is_boolean());
    assert!(matches!(
        proof["planMode"].as_str(),
        Some("alreadyPlan" | "confirmed")
    ));
    assert!(!value.to_string().contains(&pin.executable));
    assert!(value.to_string().len() < 1250);
    request.request_id = Uuid::new_v4().to_string();
    assert!(!service.execute(&principal, request).ok);
    println!(
        "cline-acp-v1 release={} image={} result={}",
        program::RELEASE,
        pin.sha256,
        proof
    );
}
