import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readAcpPeer } from "../../../lib/orchestration/acpPeer";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const peer = { name: "review-example", version: "2.1.0", peerRef: "c".repeat(64) };
const el = (name: string) => screen.getByTestId("fleet-new-run-" + name);
const change = (value: string) => fireEvent.change(el("agent"), { target: { value } });
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.plan" ? [args.request.params] : []);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-peer");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-agent");
  fireEvent.change(el("objective"), { target: { value: "Inspect a fixture" } });
  fireEvent.change(el("project"), { target: { value: "example" } });
}

it("passes the peer reference from the main window to a pending plan without paths or arguments", async () => {
  await open();
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("review-example · 2.1.0");
  expect(screen.getByTestId("fleet-acp-peer")).not.toHaveTextContent(peer.peerRef);
  expect(screen.queryByTestId("fleet-request-model")).toBeNull();
  expect(el("scope")).toHaveValue("read");
  fireEvent.click(el("submit"));
  expect(await screen.findByTestId("fleet-plan-approve")).toBeVisible();
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: peer.peerRef,
  }]);
});

it("requires reselection after replacement, temporary absence and Vault changes", async () => {
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: null }));
  expect(el("submit")).toBeDisabled();
  act(() => fleet.setState({ acpV2Peer: peer }));
  expect(el("submit")).toBeDisabled();
  change("Codex");
  change("acp-v2");
  expect(el("submit")).toBeEnabled();
  act(() => fleet.setState({ acpV2Peer: { ...peer, peerRef: "a".repeat(64) } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(await fleet.getState().createRunWithTasks({
    projectId: "example", baseRef: "main", objective: "test", leadAgent: "acp-v2", acpPeerRef: peer.peerRef,
  })).toBe(false);
  change("Claude Code");
  change("acp-v2");
  expect(el("submit")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(el("submit")).toBeDisabled();
  expect(requests()).toEqual([]);
});

it("hides the managed version without a compatible Core or for a detached window", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  await open();
  expect(screen.queryByRole("option", { name: "ACP v2" })).toBeNull();
  act(() => fleet.setState({ acpV2Peer: peer, windowLabel: "detached" }));
  expect(screen.queryByRole("option", { name: "ACP v2" })).toBeNull();
  act(() => { setLocale("zh-CN"); fleet.setState({ windowLabel: "main" }); });
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("启动时仍需核对程序摘要");
  change("Codex");
  expect(screen.queryByTestId("fleet-acp-peer")).toBeNull();
});

it("never projects untrusted labels or accepts extra worker configuration", () => {
  expect(readAcpPeer(peer)).toEqual(peer);
  for (const bad of [{ version: "" }, { name: "/tmp/program" }, { version: "1\n2" },
    { args: ["--flag"] }, { peerRef: "A".repeat(64) }, { peerRef: null }]) {
    expect(readAcpPeer({ ...peer, ...bad })).toBeNull();
  }
});

const text = { ...peer, isolation: "windows-lpac-text-v1" as const };

it("clears write access, hides optional tools and submits only the host-pinned offline peer", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-text");
  await open();
  fireEvent.change(el("scope"), { target: { value: "edit" } });
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("Windows offline ACP v2 · offline-example · 1.0");
  expect(el("scope")).toHaveValue("read");
  expect(el("scope")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("Only task text reaches the offline program");
  expect(screen.queryByTestId("fleet-request-redis-version")).toBeNull();
  expect(screen.queryByTestId("fleet-request-document-edit")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("进程退出后会话结束");
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("离线程序只接收任务文字");
  change("Codex");
  expect(el("scope")).toBeEnabled();
  expect(el("scope")).toHaveValue("read");
  change("acp-v2");
  fireEvent.click(el("submit"));
  expect(await screen.findByTestId("fleet-plan-approve")).toBeVisible();
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: "d".repeat(64),
  }]);
});

it("invalidates a pending selection across an isolation change even when the displayed version is the same", async () => {
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: text }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  act(() => fleet.setState({ acpV2Peer: peer }));
  expect(el("submit")).toBeDisabled();
  expect(requests()).toEqual([]);
});

it("prevents alternate program arguments, tools, write access and unknown isolation modes", async () => {
  expect(readAcpPeer(text)).toEqual(text);
  for (const isolation of ["unknown", null, false, "", "windows-lpac-text-v2"]) {
    expect(readAcpPeer({ ...peer, isolation })).toBeNull();
  }
  await open();
  act(() => fleet.setState({ acpV2Peer: text, capabilities: [
    "run.plan", "run.tools", "db.postgres", "session.ssh", "workspace.test", "delegate.plan", "model.review",
  ] }));
  for (const patch of [
    { allowWrite: true }, { requestRedisVersion: true }, { requestPostgres: true },
    { remoteCheck: "terminal.run" as const }, { workspaceAction: "workspace.test" as const },
    { requestModel: true }, { leadAgent: "acp-v2:other" }, { requestFileStat: true },
  ]) {
    expect(await fleet.getState().createRunWithTasks({
      projectId: "example", baseRef: "main", objective: "test", leadAgent: "acp-v2", acpPeerRef: text.peerRef,
      ...patch,
    })).toBe(false);
  }
  expect(requests()).toEqual([]);
});

async function offlinePlan(query = "") {
  window.history.replaceState({}, "", "/?fleetFixture=acp-text" + query);
  await open();
  change("acp-v2");
  fireEvent.click(el("submit"));
  expect(await screen.findByTestId("fleet-acp-text-approval")).toHaveTextContent("offline-example · 1.0");
  return fleet.getState().tasks.find((t) => t.planOnly && t.agentId === "acp-v2")!;
}

const decisions = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.approve" ? [args.request.params] : []);

it("binds the main-window decision to the reviewed text program, denying extra access", async () => {
  const task = await offlinePlan();
  expect(screen.getByTestId("fleet-acp-text-approval")).toHaveTextContent("No workspace, credentials, network or tools");
  const approve = (scope?: string[]) => fleet.getState().approvePlan(task.runId, "approve", "example", "main", scope);
  expect(await approve()).toBe(false);
  expect(await approve(["worktree:read", "worktree:write"])).toBe(false);
  expect(decisions()).toEqual([]);
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(decisions()).toEqual([{
    runId: task.runId, decision: "approve", expectedBaseRef: "main", expectedProjectId: "example",
    approvedScope: ["worktree:read"], acpPeerRef: "d".repeat(64),
  }]);
});

it("withdraws text-only approval when the root grant closes and keeps cancellation available", async () => {
  await offlinePlan();
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((c) => c !== "run.approve") }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeEnabled();
  expect(screen.getByTestId("fleet-acp-text-approval")).toHaveTextContent("Review this plan");
  fireEvent.click(screen.getByTestId("fleet-plan-approve"));
  expect(decisions()).toEqual([]);
  act(() => fleet.setState({ capabilities }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeEnabled();
});

it("requires readback when the empty selection gets an unexpected document acknowledgment", async () => {
  const task = await offlinePlan("&acpApproval=unexpected-file");
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  const hint = screen.getByTestId("fleet-acp-text-approval");
  expect(hint).toHaveAttribute("role", "alert");
  expect(hint).toHaveTextContent("could not be verified");
  expect(screen.getByTestId("fleet-error-banner")).toHaveTextContent("Refresh the task");
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(hint).toHaveTextContent("无法核实程序审批结果");
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-reconnect")); });
  expect(screen.queryByTestId("fleet-plan-approve")).toBeNull();
  expect(screen.queryByTestId("fleet-error-banner")).toBeNull();
  expect(fleet.getState().selectedTaskId).toBe(task.id);
  expect(decisions()).toHaveLength(1);
  expect(decisions()[0]).not.toHaveProperty("acpDocumentReview");
});

it("does not label a replacement root with the earlier task's receipt", async () => {
  const task = await offlinePlan();
  invoke.mockImplementationOnce(async (_, { request }) => ({
    ok: true, requestId: request.requestId, seq: String(BigInt(fleet.getState().watermarkSeq) + 1n), next: "observe_run",
    result: { runId: task.runId, decision: "approve", affectedTasks: 1 },
  }));
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(screen.getByTestId("fleet-acp-text-approval")).toHaveTextContent("Execution has not been confirmed");
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeDisabled();
  const replacement = { ...task, id: "another" };
  act(() => fleet.setState({ tasks: [replacement], selectedTaskId: replacement.id }));
  expect(screen.getByTestId("fleet-acp-text-approval")).toHaveTextContent("Review this plan");
  expect(screen.getByTestId("fleet-acp-text-approval")).not.toHaveTextContent("Approval received");
  expect(decisions()).toHaveLength(1);
});

it("can cancel an offline plan after its provisioned peer has changed", async () => {
  const task = await offlinePlan();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  act(() => { vault.setState({ transitionPending: false }); fleet.setState({ acpV2Peer: text }); });
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-text-approval")).toHaveTextContent("configured peer changed");
  expect(await fleet.getState().approvePlan(task.runId, "approve", "example", "main", ["worktree:read"])).toBe(false);
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-cancel")); });
  expect(decisions()).toEqual([{
    runId: task.runId, decision: "cancel", expectedBaseRef: "main", expectedProjectId: "example",
  }]);
});

it("pairs the offline Linux peer with an explicit read-only owner decision", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-linux");
  await open();
  change("acp-v2");
  const peerView = screen.getByTestId("fleet-acp-peer");
  expect(peerView).toHaveTextContent("Linux offline ACP v2 · linux-example · 1.0");
  expect(peerView).toHaveTextContent("no project folder, login or external network");
  expect(el("scope")).toBeDisabled();
  expect(el("scope")).toHaveValue("read");
  fireEvent.click(el("submit"));
  const approval = await screen.findByTestId("fleet-acp-text-approval");
  expect(approval).toHaveTextContent("Only approved public text");
  expect(screen.getByTestId("fleet-acp-linux-boundary")).toHaveTextContent("3".repeat(64));
  expect(requests()[0].acpPeerRef).toBe("3".repeat(64));
  act(() => setLocale("zh-CN"));
  expect(approval).toHaveTextContent("每次会话前核对配套程序");
  expect(approval).toHaveTextContent("请核对配对标识");
  act(() => fleet.setState({ acpV2Peer: text }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeEnabled();
  expect(decisions()).toEqual([]);
});

it("rejects implicit Linux workspace and background recovery", () => {
  const linux = { ...peer, isolation: "linux-bwrap-text-v1" };
  expect(readAcpPeer(linux)).toEqual(linux);
  expect(readAcpPeer({ ...linux, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...linux, isolation: "linux-bwrap-workspace-v1" })).toBeNull();
  expect(readAcpPeer({ ...linux, tool: "shell" })).toBeNull();
});

it("reviews a sandboxed macOS module without allowing the Windows peer to approve it", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-macos");
  await open();
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("macOS offline ACP v2 · wasi-example · 1.0");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("WebAssembly");
  expect(el("scope")).toBeDisabled();
  expect(el("scope")).toHaveValue("read");
  expect(screen.queryByTestId("fleet-request-redis-version")).toBeNull();
  fireEvent.click(el("submit"));
  const approval = await screen.findByTestId("fleet-acp-text-approval");
  expect(approval).toHaveTextContent("signed App Sandbox helper");
  expect(approval).not.toHaveTextContent("AppContainer");
  expect(requests()[0].acpPeerRef).toBe("e".repeat(64));
  act(() => setLocale("zh-CN"));
  expect(approval).toHaveTextContent("签名的 App Sandbox 辅助程序");
  act(() => fleet.setState({ acpV2Peer: text }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeEnabled();
  expect(decisions()).toEqual([]);
});

it("requires the exact macOS isolation mode and rejects wider scopes before IPC", async () => {
  const mac = { ...text, isolation: "macos-wasi-text-v1" as const };
  expect(readAcpPeer(mac)).toEqual(mac);
  expect(readAcpPeer({ ...mac, isolation: "macos-wasi-text-v2" })).toBeNull();
  expect(readAcpPeer({ ...mac, worker: "/tmp/file.wasm" })).toBeNull();
  await open();
  act(() => fleet.setState({ acpV2Peer: mac }));
  expect(await fleet.getState().createRunWithTasks({
    projectId: "example", objective: "test", baseRef: "main", leadAgent: "acp-v2",
    acpPeerRef: mac.peerRef, allowWrite: true,
  })).toBe(false);
  expect(requests()).toEqual([]);
});

it("binds one eligible Linux replay option to the exact host peer without accepting it on text helpers", async () => {
  const configured = { ...peer, activeResume: true as const };
  expect(readAcpPeer(configured)).toEqual(configured);
  for (const invalid of [false, "true", null, 1]) {
    expect(readAcpPeer({ ...configured, activeResume: invalid })).toBeNull();
  }
  for (const isolation of ["macos-wasi-text-v1", "windows-lpac-text-v1"]) {
    expect(readAcpPeer({ ...configured, isolation })).toBeNull();
  }
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery");
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent("can reconnect once");
  expect(notice).toHaveTextContent("The prompt is never resent");
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("可重连一次");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: "f".repeat(64),
  }]);
});

it("keeps the resident opt-in distinct from first-turn recovery and binds the reviewed peer", async () => {
  const configured = { ...peer, activeResume: true as const, residentResume: true as const };
  expect(readAcpPeer(configured)).toEqual(configured);
  expect(readAcpPeer({ ...peer, residentResume: true })).toBeNull();
  for (const mode of ["windows-lpac-text-v1", "macos-wasi-text-v1"]) {
    expect(readAcpPeer({ ...configured, isolation: mode })).toBeNull();
  }
  for (const invalid of [false, null, 1, "true"]) {
    expect(readAcpPeer({ ...configured, residentResume: invalid })).toBeNull();
  }
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&resident=1");
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent("including follow-up answers");
  expect(notice).toHaveTextContent("one reconnection per read-only dispatch");
  change("Codex");
  expect(screen.queryByTestId("fleet-acp-peer")).toBeNull();
  change("acp-v2");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("须逐条核对已接受消息的顺序");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: "e".repeat(64),
  }]);
});

it("admits only a separately pinned active ACP background policy", () => {
  const configured = { ...peer, activeResume: true as const, backgroundResume: true as const };
  expect(readAcpPeer(configured)).toEqual(configured);
  expect(readAcpPeer({ ...configured, residentResume: true })).toEqual({ ...configured, residentResume: true });
  expect(readAcpPeer({ ...peer, backgroundResume: true })).toBeNull();
  expect(readAcpPeer({ ...peer, residentResume: true, backgroundResume: true })).toBeNull();
  for (const isolation of ["macos-wasi-text-v1", "windows-lpac-text-v1"]) {
    expect(readAcpPeer({ ...configured, isolation })).toBeNull();
  }
  for (const backgroundResume of [false, "yes", null, 1, undefined]) {
    expect(readAcpPeer({ ...configured, backgroundResume })).toBeNull();
  }
  expect(readAcpPeer({ ...configured, background: [] })).toBeNull();
});

it.each([false, true])("reviews the exact opted-in background peer, resident=%s", async (resident) => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&resident=" + Number(resident));
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent(resident ? "including follow-up answers" : "Only the first read-only turn");
  expect(notice).toHaveTextContent("active terminals, tool calls and direct child sessions must match");
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent(resident ? "包括后续答复回合" : "仅首个只读回合");
  expect(notice).toHaveTextContent("终端、工具调用和直属子会话，不重发提示词");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: (resident ? "a" : "b").repeat(64),
  }]);
});

it("requires a fresh selection when the same named program loses background recovery", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1");
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: { ...peer, activeResume: true, peerRef: "f".repeat(64) } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(requests()).toEqual([]);
});

it("requires positive active, background and completed-history consent for the new policy", () => {
  const policy = { ...peer, backgroundHistoryResume: true };
  expect(readAcpPeer(policy)).toBeNull();
  expect(readAcpPeer({ ...policy, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...policy, backgroundResume: true })).toBeNull();
  const configured = { ...policy, activeResume: true, backgroundResume: true };
  expect(readAcpPeer(configured)).toEqual(configured);
  for (const backgroundHistoryResume of [false, undefined, null, "true", 1]) {
    expect(readAcpPeer({ ...configured, backgroundHistoryResume })).toBeNull();
  }
  for (const isolation of ["macos-wasi-text-v1", "windows-lpac-text-v1", "macos-wasi-workspace-v1", "windows-lpac-workspace-v1"]) {
    expect(readAcpPeer({ ...configured, isolation })).toBeNull();
  }
});

it.each([false, true])("shows an independent completed-history policy, resident=%s", async (resident) => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundHistoryResume=1&resident=" + Number(resident));
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent(resident ? "including follow-up answers" : "Only the first read-only turn");
  expect(notice).toHaveTextContent("final results of finished background work");
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("已结束后台工作的最终结果");
  expect(notice).toHaveTextContent("不会重发提示词");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: (resident ? "6" : "7").repeat(64),
  }]);
});

it("disarms plan submission when the same named host drops completed-history verification", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundHistoryResume=1");
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: { ...peer, activeResume: true, backgroundResume: true, peerRef: "b".repeat(64) } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(requests()).toEqual([]);
});

it("requires a tree-specific background pin and rejects the completed-history or offline variants", () => {
  const nested = { ...peer, backgroundTreeResume: true };
  expect(readAcpPeer(nested)).toBeNull();
  expect(readAcpPeer({ ...nested, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...nested, backgroundResume: true })).toBeNull();
  const enabled = { ...nested, activeResume: true, backgroundResume: true };
  expect(readAcpPeer(enabled)).toEqual(enabled);
  expect(readAcpPeer({ ...enabled, backgroundHistoryResume: true })).toBeNull();
  for (const backgroundTreeResume of [false, null, 0, "true", undefined]) {
    expect(readAcpPeer({ ...enabled, backgroundTreeResume })).toBeNull();
  }
  for (const isolation of ["macos-wasi-text-v1", "windows-lpac-text-v1", "macos-wasi-workspace-v1", "windows-lpac-workspace-v1"]) {
    expect(readAcpPeer({ ...enabled, isolation })).toBeNull();
  }
});

it.each([false, true])("binds the reviewed full hierarchy and original policy to a read-only plan, resident=%s", async (resident) => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundTreeResume=1&resident=" + Number(resident));
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent(resident ? "including follow-up answers" : "Only the first read-only turn");
  expect(notice).toHaveTextContent("up to four child levels");
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("各层所属会话");
  expect(notice).toHaveTextContent("最多四层子会话");
  expect(notice).toHaveTextContent("不会重发提示词");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: (resident ? "4" : "5").repeat(64),
  }]);
});

it("cannot reuse a tree approval for the same named peer with different recovery permissions", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundTreeResume=1");
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: {
    ...peer, activeResume: true, backgroundResume: true, backgroundHistoryResume: true, peerRef: "7".repeat(64),
  } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(requests()).toEqual([]);
});

it("requires separate mixed-tree consent and keeps the two older recovery modes distinct", () => {
  const base = { ...peer, activeResume: true, backgroundResume: true, backgroundTreeHistoryResume: true };
  expect(readAcpPeer(base)).toBeNull();
  const combined = { ...base, backgroundTreeResume: true };
  expect(readAcpPeer(combined)).toEqual(combined);
  expect(readAcpPeer({ ...combined, backgroundHistoryResume: true })).toBeNull();
  expect(readAcpPeer({ ...combined, isolation: "macos-wasi-workspace-v1" })).toBeNull();
  for (const backgroundTreeHistoryResume of [false, null, undefined, "true", 1]) {
    expect(readAcpPeer({ ...combined, backgroundTreeHistoryResume })).toBeNull();
  }
});

it.each([false, true])("binds the authorized history policy to the original plan, resident=%s", async (resident) => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundTreeResume=1"
    + "&backgroundTreeHistoryResume=1&resident=" + Number(resident));
  await open();
  change("acp-v2");
  const notice = screen.getByTestId("fleet-acp-peer");
  expect(notice).toHaveTextContent(resident ? "including follow-up answers" : "Only the first read-only turn");
  expect(notice).toHaveTextContent("completed outcomes and live controls for every owner");
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("已结束工作的最终结果与当前控制权限");
  fireEvent.click(el("submit"));
  await screen.findByTestId("fleet-plan-approve");
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: (resident ? "ab" : "cd").repeat(32),
  }]);
});

it("withdraws planning if the same peer now permits only a fully live hierarchy", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundTreeResume=1&backgroundTreeHistoryResume=1");
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: {
    ...peer, activeResume: true, backgroundResume: true, backgroundTreeResume: true, peerRef: "5".repeat(64),
  } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(requests()).toEqual([]);
});
