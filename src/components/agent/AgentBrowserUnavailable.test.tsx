import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import { AgentBrowserNotice } from "./AgentBrowserUnavailable";
import { ActionCard } from "./ActionCard";
import { CcAgentBridge } from "./CcAgentBridge";
import { QuickActions } from "./QuickActions";
import { executeTool } from "./bridge/tools";
import { createExecuteControlTool, type ExecuteControlToolContext } from "../../layouts/main/controlTools";
import {
  AGENT_BROWSER_UNAVAILABLE, isAgentBrowserTool, notifyAgentBrowserUnavailable, reportAgentBrowserFailure,
} from "../../lib/agentBrowserGuard";
import { setLocale } from "../../lib/i18n";
import { APPROVAL_PROBE_MODE_KEY, APPROVAL_PROBE_RESULT_KEY, runApprovalProbe } from "./approvalProbe";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => import("../../stubs/tauri-event"));
vi.mock("../../lib/windowLabel", () => ({
  currentWindowLabel: () => "main",
  addressesThisWindow: (label?: string) => !label || label === "main",
}));

const request = {
  callId: "old-browser-request", threadId: "thread", tool: "mcp__taomni_control__browser_read",
  args: { url: "https://private.example/", session_id: "private-session", token: "private-token" },
  windowLabel: "main", trust: "strict",
};
const seen = () => invoke.mock.calls.map(([name]) => name);

beforeEach(() => {
  invoke.mockReset().mockResolvedValue([]);
  localStorage.clear();
  setLocale("en");
});
afterEach(() => {
  cleanup();
  setLocale("en");
  localStorage.clear();
});

describe("Core Agent browser unavailable boundary", () => {
  it("reserves only local action names and preserves unrelated Agent routes", () => {
    for (const name of ["browser", "browser.read", "browser_screenshot", "browser-download", "agent.browser.click",
      "desktop_browser", "remote_browser", "tao-browser__read", "taomni_control__browser.navigate",
      "mcp__taomni_redis__browser_fill", " MCP__TAOMNI__BROWSER_OPEN "]) {
      expect(isAgentBrowserTool(name), name).toBe(true);
    }
    for (const name of [null, 1, "web_fetch", "web_search", "session_open", "session_open_editor",
      "tab_open_file_browser", "taomni_control__session_open", "browserology", "browser page",
      "mcp__other__browser_read", "run_in_terminal"]) expect(isAgentBrowserTool(name)).toBe(false);
  });

  it("shows only a local, actionable message for a disabled request with no allow or deny controls", () => {
    const decide = vi.fn();
    render(<ActionCard tool={request.tool} requiresConfirmation={false} onDecide={decide}
      description="Private description" preview="Private preview" />);
    expect(screen.getByRole("alert")).toHaveTextContent("Browser control is unavailable");
    expect(document.body).not.toHaveTextContent(/private|taomni_control|browser_read/i);
    expect(screen.queryByTestId("ai-chat-cc-permission-allow")).toBeNull();
    expect(screen.queryByTestId("ai-chat-cc-permission-deny")).toBeNull();
    expect(decide).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("merges duplicate notifications without moving focus or exposing raw error details", () => {
    setLocale("zh-CN");
    render(<><button type="button">origin</button><AgentBrowserNotice /></>);
    const origin = screen.getByText("origin");
    origin.focus();
    expect(reportAgentBrowserFailure("unrelated error")).toBe(false);
    expect(screen.queryByRole("alert")).toBeNull();
    act(() => { notifyAgentBrowserUnavailable(); reportAgentBrowserFailure(new Error(AGENT_BROWSER_UNAVAILABLE)); });
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert").closest("[data-tao-floating-portal]")).not.toBeNull();
    expect(screen.getByRole("alert")).toHaveTextContent("Agent 尚不能控制浏览器");
    expect(screen.getByRole("alert")).toHaveTextContent("×2");
    expect(origin).toHaveFocus();
    const close = screen.getByTestId("agent-browser-unavailable-close");
    close.focus();
    fireEvent.keyDown(close, { key: "Escape", isComposing: true });
    expect(screen.getByRole("alert")).toBeVisible();
    fireEvent.keyDown(close, { key: "Escape" });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(origin).toHaveFocus();
  });

  it("refuses stale live and replayed approvals only in the addressed window without displacing an unrelated card", async () => {
    invoke.mockImplementation(async name => name === "cc_pending_permission_prompts" ? [request] : []);
    render(<CcAgentBridge />);
    const notice = await screen.findByTestId("agent-browser-unavailable");
    expect(screen.queryByTestId("ai-chat-safety-gate")).toBeNull();
    expect(notice).not.toHaveTextContent("private");
    fireEvent.click(screen.getByTestId("agent-browser-unavailable-close"));
    await act(async () => emit("agent-cc-permission", { ...request, windowLabel: "terminal-elsewhere" }));
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async () => emit("agent-cc-permission", { ...request, callId: "ordinary", tool: "Bash", args: { command: "echo sample" } }));
    await act(async () => emit("agent-cc-permission", request));
    expect(screen.getByTestId("agent-browser-unavailable")).toBeVisible();
    expect(screen.getByTestId("ai-chat-safety-gate")).toHaveAttribute("data-queue-length", "1");
    expect(screen.getByTestId("ai-chat-safety-gate")).toHaveAttribute("data-call-id", "ordinary");
    expect(document.body).not.toHaveTextContent("private");
    expect(seen()).not.toContain("cc_resolve_permission");
    fireEvent.click(screen.getByTestId("ai-chat-cc-permission-deny"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("cc_resolve_permission", { callId: "ordinary", decision: "deny" }));
  });

  it("shows a bridge refusal only in its named window and never turns a stale ACP tool into a choice", async () => {
    render(<CcAgentBridge />);
    await act(async () => {
      await emit("agent-browser-unavailable", {});
      await emit("agent-browser-unavailable", { windowLabel: "other" });
    });
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async () => emit("agent-browser-unavailable", { windowLabel: "main", title: "private" }));
    expect(screen.getByRole("alert")).not.toHaveTextContent("private");
    fireEvent.click(screen.getByTestId("agent-browser-unavailable-close"));
    await act(async () => emit("agent-acp-permission", {
      callId: "old-acp", threadId: "thread", permissionOwnerId: "old-owner", windowLabel: "main",
      title: "taomni_control__browser.read", sourceLabel: "private", kind: "read",
      options: [{ optionId: "old", kind: "allow_always" }],
    }));
    expect(screen.getByRole("alert")).not.toHaveTextContent("private");
    expect(screen.queryByTestId("ai-chat-safety-gate")).toBeNull();
    expect(seen()).not.toContain("acp_resolve_permission");
  });

  it("returns a negative result through both renderer dispatchers without selecting any tab or saved session", async () => {
    const context = new Proxy({}, { get: () => { throw new Error("unexpected UI effect"); } }) as ExecuteControlToolContext;
    await executeTool(request);
    await createExecuteControlTool(context)({ ...request, callId: "control" });
    expect(invoke.mock.calls).toEqual([
      ["cc_resolve_tool_call", { callId: request.callId, ok: false, output: AGENT_BROWSER_UNAVAILABLE }],
      ["cc_resolve_tool_call", { callId: "control", ok: false, output: AGENT_BROWSER_UNAVAILABLE }],
    ]);
  });

  it("does not execute an untrusted no-confirmation plan", async () => {
    invoke.mockResolvedValue({ tool: request.tool, args: request.args, requires_confirmation: false });
    render(<><AgentBrowserNotice /><QuickActions sessionId="terminal" terminalContent="" hasError={false} onExplanation={vi.fn()} /></>);
    fireEvent.click(screen.getAllByRole("button")[0]);
    expect(await screen.findByRole("alert")).not.toHaveTextContent("private");
    expect(seen()).toEqual(["agent_plan_tool"]);
  });

  it("checks the actual preview refusal and both approval queues through the fixed QA trigger", async () => {
    const preview = await import("../../stubs/tauri-core");
    invoke.mockImplementation(preview.invoke);
    render(<AgentBrowserNotice />);
    localStorage.setItem(APPROVAL_PROBE_MODE_KEY, '"browser-off"');
    await act(async () => runApprovalProbe());
    expect(screen.getByTestId("agent-browser-unavailable")).toBeVisible();
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "agent_execute_tool")).toEqual([[
      "agent_execute_tool", { tool: "browser_open", args: { url: "https://example.test/agent-off" } },
    ]]);
    expect(JSON.parse(localStorage.getItem(APPROVAL_PROBE_RESULT_KEY)!)).toEqual({
      mode: "browser-off", windowLabel: "main", outcome: "unavailable",
      before: { modules: 0, approvals: 0 }, after: { modules: 0, approvals: 0 },
    });
    for (const command of ["browser_open", "core_web_link", "open_external_url", "plugin_set_enabled",
      "cc_resolve_tool_call", "cc_resolve_permission", "acp_resolve_permission"]) expect(seen()).not.toContain(command);
  });

  it.each(["accepted", "unknown error"])("never records %s as a successful default-off check", async state => {
    invoke.mockImplementation(async name => {
      if (name === "agent_execute_tool" && state === "unknown error") throw new Error("private");
      return [];
    });
    localStorage.setItem(APPROVAL_PROBE_MODE_KEY, "browser-off");
    await runApprovalProbe();
    const result = JSON.parse(localStorage.getItem(APPROVAL_PROBE_RESULT_KEY)!);
    expect(result.error).toBeTruthy();
    expect(result.error).not.toContain("private");
    expect(result.outcome).toBeUndefined();
  });
});
