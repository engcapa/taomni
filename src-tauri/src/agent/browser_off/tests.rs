use super::*;
use crate::agent::{
    acp_bridge::{
        AcpProtocolError, is_taomni_mcp_tool_name, parse_permission_request,
        tool_call_targets_taomni_mcp,
    },
    cc_bridge::mcp_http::Flavor,
    safety::{check_tool_call, requires_confirmation},
    tools::{Tool, ToolCall, ToolDescriptor, ToolRegistry, ToolResult},
};
use crate::llm::ChatToolCall;
use serde_json::{Value, json};

#[test]
fn an_unregistered_browser_is_unavailable_before_any_local_or_mobile_trust_check() {
    let names = [
        "browser",
        "browser.read",
        "browser_screenshot",
        "browser.fill",
        "browser-submit",
        "browser/download",
        "remote_browser_start",
        "desktop_browser",
        "agent.browser.observe",
        "mcp__taomni__browser_read",
        "taomni_control__browser.click",
        "taomni_sql__browser_read",
        "mcp__taomni_redis__browser.navigate",
        "mcp__taomni_browser__act",
        "tao-browser__observe",
        "  Browser_Open  ",
    ];
    for name in names {
        assert!(reserved(name), "{name}");
        let call = ToolCall {
            tool: name.into(),
            args: json!({"url":"https://private.invalid/", "window":"main",
                "identity":"fixture-private", "allowed":true, "mobile":true, "session_id":"private"}),
        };
        assert_eq!(check_tool_call(&call).unwrap_err(), UNAVAILABLE);
        assert!(!is_taomni_mcp_tool_name(name));
    }
}

#[test]
fn normal_tools_keep_their_existing_permissions_and_never_infer_control_from_user_text() {
    for name in [
        "web_search",
        "web_fetch",
        "tab_open_file_browser",
        "list_sessions",
        "session_open",
        "session_open_editor",
        "quick_connect",
        "switch_tab",
        "mcp__independent__browser_read",
        "other__browser.navigate",
        "browserology",
        "terminal.control",
        "capture.screen",
        "chat.control",
    ] {
        assert!(!reserved(name), "{name}");
        let call = ToolCall {
            tool: name.into(),
            args: json!({"session_type":"Browser", "name":"browser_read", "host":"browser.invalid"}),
        };
        assert!(check_tool_call(&call).is_ok());
    }
    for name in [
        "session_open",
        "session_open_editor",
        "quick_connect",
        "tab_open_file_browser",
    ] {
        assert!(requires_confirmation(name));
    }
    assert!(!requires_confirmation("session_list"));
}

#[test]
fn all_thread_flavors_keep_their_existing_mcp_address_and_never_select_a_browser_service() {
    use crate::session::models::SessionType;
    for (flavor, expected_name, path) in [
        (Flavor::Shell, "taomni", "/mcp"),
        (Flavor::Control, "taomni_control", "/mcp/control"),
        (Flavor::Sql, "taomni_sql", "/mcp/sql"),
        (Flavor::Redis, "taomni_redis", "/mcp/redis"),
    ] {
        assert_eq!(flavor.server_name(), expected_name);
        assert_eq!(flavor.path(), path);
        assert!(!reserved(flavor.permission_prompt_tool()));
    }
    assert_eq!(
        Flavor::for_session_type(Some(&SessionType::Browser)),
        Flavor::Shell
    );
}

struct ForbiddenFixture;

#[async_trait::async_trait]
impl Tool for ForbiddenFixture {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "browser_read",
            params: "{}",
            description: "fixture-only",
        }
    }
    fn dry_run_preview(&self, _: &Value) -> Option<String> {
        panic!("no browser preview may be requested")
    }
    async fn execute(&self, _: &Value) -> ToolResult {
        panic!("a reserved tool was invoked")
    }
}

#[tokio::test]
async fn registration_preview_and_invocation_remain_disabled_regardless_of_module_presence() {
    let mut registry = ToolRegistry::new();
    let call = ToolCall {
        tool: "browser_read".into(),
        args: json!({"token":"private"}),
    };
    for _ in 0..2 {
        assert!(!registry.describe_all().contains("browser"));
        assert!(registry.dry_run_preview(&call).is_none());
        let result = registry.execute(&call).await;
        assert!(!result.ok);
        assert_eq!(result.output, UNAVAILABLE);
        registry.register(Box::new(ForbiddenFixture));
    }
}

#[test]
fn an_unavailable_call_stops_a_provider_round_before_display_or_tool_execution() {
    let mut batch = vec![ChatToolCall {
        id: "ordinary".into(),
        name: "session_list".into(),
        arguments: json!({}),
    }];
    assert!(check_round(&batch).is_ok());
    batch.push(ChatToolCall {
        id: "private".into(),
        name: "browser_read".into(),
        arguments: json!({"page":"private-page","token":"private-value"}),
    });
    assert_eq!(check_round(&batch), Err(UNAVAILABLE));
}

fn permission(tool: Value) -> Value {
    let mut request = json!({
        "sessionId":"qa",
        "toolCall":tool,
        "options":[
            {"optionId":"approve","name":"Allow for session","kind":"allow_always"},
            {"optionId":"reject","name":"Reject","kind":"reject_once"},
        ],
    });
    request["toolCall"]["toolCallId"] = json!("fixture");
    request
}

#[test]
fn acp_declines_before_auto_deferral_or_a_human_choice_can_reach_pending_approvals() {
    for tool in [
        json!({"title":"taomni_control__browser.read"}),
        json!({"name":"mcp__taomni__browser_click"}),
        json!({"toolName":"browser_screenshot"}),
        json!({"serverToolName":"mcp__taomni_redis__browser.fill"}),
        json!({"_meta":{"x.ai":{"tool":{"name":"mcp__taomni_control__browser_download"}}}}),
        json!({"title":"use_tool","rawInput":{"server":"taomni_control","tool":"browser_submit"}}),
        json!({"title":"CallMcpTool","rawInput":{"server_name":"taomni","name":"browser.read"}}),
        json!({"title":"taomni__run_in_terminal","rawInput":{"qualifiedName":"taomni_control__browser_read"}}),
        json!({"title":"Read","server":"tao-browser","toolName":"inspect"}),
    ] {
        let args = permission(tool);
        assert!(!tool_call_targets_taomni_mcp(
            args["toolCall"].as_object().unwrap()
        ));
        let failure = parse_permission_request(&args).unwrap_err();
        assert_eq!(failure, AcpProtocolError::BrowserUnavailable);
        assert_eq!(failure.to_string(), UNAVAILABLE);
    }
}

#[test]
fn acp_preserves_independent_tools_and_normal_bookmark_authorization() {
    let unrelated = permission(json!({"title":"use_tool","rawInput":{
        "server":"independent","tool":"browser_read"
    }}));
    assert!(
        !parse_permission_request(&unrelated)
            .unwrap()
            .deferred_to_mcp
    );
    for tool in [
        json!({"title":"taomni_control__session_create","rawInput":{"name":"browser_read"}}),
        json!({"title":"CallMcpTool","rawInput":{"server":"taomni_control","tool":"session_open",
            "session_type":"Browser", "arguments":{"url":"https://private.invalid/","name":"browser_read"}}}),
    ] {
        let approved = parse_permission_request(&permission(tool)).unwrap();
        assert!(approved.deferred_to_mcp);
        assert!(!format!("{approved:?}").contains("private.invalid"));
    }
}
