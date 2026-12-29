import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  availableModels, cancelChat, chatHistory, decideChat, publicQuestion, reviewPrompt,
} from "../../../lib/orchestration/localChat";
import { chat, localCapabilities } from "../../../lib/orchestration/localPlan";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-" + key);
const click = (key: string) => fireEvent.click(id(key));
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const command = "orchestration_local_chat";
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === command && args?.request?.command?.type === type).map(([, opts]) => opts.request);
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const prompt = "Explain a public example.";
const first = "qwen3-0-6b-q8-0";

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=local-chat");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-chat-model");
  expect(calls("askPublic")).toEqual([]);
}
async function review() {
  change("chat-model", first);
  change("chat-text", prompt);
  click("chat-review");
  await screen.findByTestId("fleet-chat-binding");
  expect(id("chat-discard")).toHaveFocus();
}

it("allows only one isolated local plan and never inherits a raw capability or a write grant", () => {
  const settings = { localChat: true, maxConcurrentSlots: 2, activeSlots: 0 };
  const context = { windowLabel: "main", ptyPresets: [], acpV2Peer: null,
    capabilities: localCapabilities(["run.plan"], "main", settings) };
  const plan: RunPlan = { projectId: "example", objective: "a public question", baseRef: "main", leadAgent: "Codex", workspaceAction: chat };
  expect(planScope(plan, context)).toEqual(["worktree:read", chat]);
  expect(localCapabilities([chat], "main", { ...settings, localChat: false })).toEqual([]);
  expect(localCapabilities([chat], "detached", settings)).toEqual([]);
  for (const other of [{ requestModel: true }, { allowWrite: true }, { requestPostgres: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const }, { leadAgent: "Taomni Built-in" }]) {
    expect(planScope({ ...plan, ...other }, context)).toBeNull();
  }
  expect(planScope(plan, { ...context, windowLabel: "satellite" })).toBeNull();
  expect(publicQuestion("文".repeat(256))).toBe(true);
  expect(publicQuestion("文".repeat(257))).toBe(false);
  for (const text of [" ", "token=secret", "x\u200b", "Bearer abcdefg", "<think>value", "<|im_start|>"]) {
    expect(publicQuestion(text)).toBe(false);
  }
});

it("separates plan approval from disclosure and does not start inference when the plan changes", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review an example");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", chat);
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(chat);
  click("new-run-submit");
  await screen.findByTestId("fleet-approve-job");
  expect(id("plan-approve")).toBeDisabled();
  click("approve-job");
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("plan-approve")).toBeDisabled();
  click("approve-job");
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, a]) => a?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", "llm.chat"]));
  expect(calls("start")).toHaveLength(0);
});

it("requires a complete model, safe text and a fresh decision, including IME and Escape", async () => {
  await open();
  expect(id("chat-text")).toBeDisabled();
  change("chat-model", first);
  change("chat-text", "password=blocked");
  expect(id("chat-review")).toBeDisabled();
  await review();
  expect(id("chat-binding")).toHaveTextContent("disp-141");
  expect(id("chat-binding")).toHaveTextContent("Qwen3-0.6B-Q8_0.gguf");
  expect(id("chat-text")).toHaveAttribute("readonly");
  expect(id("chat-confirm")).toBeDisabled();
  click("chat-consent");
  fireEvent.keyDown(id("chat-consent"), { key: "Escape", isComposing: true, keyCode: 229 });
  expect(id("chat-confirm")).toBeEnabled();
  fireEvent.keyDown(id("chat-discard"), { key: "Escape" });
  await screen.findByText(/Review discarded/);
  expect(id("chat-text")).toHaveValue("");
  expect(id("chat-text")).toHaveFocus();
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toEqual([]);
  await review();
  expect(id("chat-consent")).not.toBeChecked();
  act(() => setLocale("zh-CN"));
  expect(id("chat-confirm")).toHaveTextContent("运行并交付一次");
  click("chat-discard");
  await waitFor(() => expect(calls("dismiss")).toHaveLength(2));
});

it("sends only the reviewed ID, keeps text out of history and withdraws a ready answer", async () => {
  await open();
  await review();
  click("chat-consent");
  click("chat-confirm");
  await screen.findByText(/Answer available for one collection/);
  expect(calls("start")).toEqual([{ ...binding, command: { type: "start", confirmed: true, review: expect.any(String),
    acknowledgePublicChat: true } }]);
  expect(id("chat-history")).not.toHaveTextContent(prompt);
  expect(JSON.stringify(fleet.getState())).not.toContain(prompt);
  expect(screen.queryByTestId("fleet-chat-text")).toBeNull();
  click("chat-stop");
  await screen.findByText(/Answer withdrawn/);
  expect(calls("cancel")[0].command.operationId).toHaveLength(36);
  expect(id("chat-text")).toHaveValue("");
  expect(id("chat-review")).toBeDisabled();
});

it("retires a held review on task change and on Vault lock", async () => {
  await open();
  await review();
  click("task-item-T-142");
  await screen.findByTestId("fleet-chat-empty");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0].taskId).toBe("T-141");
  expect(screen.queryByTestId("fleet-chat-binding")).toBeNull();
  click("task-item-T-141");
  await screen.findByTestId("fleet-chat-model");
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-chat-panel")).toBeNull();
  expect(calls("dismiss")).toHaveLength(2);
  expect(calls("start")).toEqual([]);
});

it("rejects a changed digest and allows only a fresh review after refresh", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=local-chat&staleChat=1");
  await open();
  change("chat-model", first);
  change("chat-text", prompt);
  click("chat-review");
  await screen.findByText(/did not match this review/);
  expect(screen.queryByTestId("fleet-chat-confirm")).toBeNull();
  expect(id("chat-text")).toHaveValue("");
  expect(calls("start")).toHaveLength(0);
  window.history.replaceState({}, "", "/?fleetFixture=local-chat");
  click("chat-refresh");
  await waitFor(() => expect(id("chat-model")).toBeEnabled());
  await review();
});

it("refuses stale envelopes and unsolicited start, output and path fields", async () => {
  const files = await availableModels(binding);
  const good = await reviewPrompt(binding, files[0], prompt);
  for (const change of [{ maxTokens: 200 }, { file: "/data" }, { version: "other" },
    { model: files[1] }, { promptBytes: 3 }, { cliSha256: "0".repeat(64) }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", ...good, target: { ...good.target, ...change } });
    await expect(reviewPrompt(binding, files[0], prompt)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "models", models: [files[0], files[0]] });
  await expect(availableModels(binding)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [], text: "never" });
  await expect(chatHistory(binding)).rejects.toThrow();
  expect(() => decideChat(binding, { ...good, expiresAtMs: 10 }, true)).toThrow();
  await expect(cancelChat(binding, "invalid")).rejects.toThrow();
});
