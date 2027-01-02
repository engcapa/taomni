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
import { worktreeViewport } from "./worktreeReviewOwnerLoss";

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
  vi.unstubAllGlobals();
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

const ownerLosses = ["subscription", "vault", "slot", "dispatch", "duplicateDispatch", "capability", "selection",
  "error", "loading", "settingsOpen", "newRunOpen", "page", "visibility"] as const;
type OwnerLoss = typeof ownerLosses[number];
function transientOwnerLoss(reason: OwnerLoss) {
  const state = fleet.getState();
  if (reason === "subscription") {
    fleet.setState({ subscriptionId: "temporary" });
    fleet.setState({ subscriptionId: state.subscriptionId });
  } else if (reason === "vault") {
    const previous = vault.getState().transitionPending;
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: previous });
  } else if (reason === "slot" || reason === "dispatch" || reason === "duplicateDispatch") {
    fleet.setState({ tasks: state.tasks.map((task) => reason === "duplicateDispatch" && task.id === "T-142"
      ? { ...task, activeDispatchId: "disp-141" } : task.id === "T-141" && reason !== "duplicateDispatch"
        ? { ...task, ...(reason === "slot" ? { slotHeld: false } : { activeDispatchId: "temporary" }) } : task) });
    fleet.setState({ tasks: state.tasks });
  } else if (reason === "capability") {
    fleet.setState({ capabilities: state.capabilities.filter((item) => item !== chat) });
    fleet.setState({ capabilities: state.capabilities });
  } else if (reason === "selection") {
    fleet.setState({ selectedTaskId: "T-142" });
    fleet.setState({ selectedTaskId: state.selectedTaskId });
  } else if (reason === "page") {
    fleet.setState({ page: "usage" });
    fleet.setState({ page: state.page });
  } else if (reason === "error") {
    fleet.setState({ error: "Unavailable" });
    fleet.setState({ error: state.error });
  } else if (reason === "visibility") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else {
    fleet.setState({ [reason]: true });
    fleet.setState({ [reason]: state[reason] });
  }
}

it.each(ownerLosses)("retires local chat consent even when a transient %s interruption is restored before render", async (reason) => {
  await open();
  await review();
  click("chat-consent");
  const stale = id("chat-confirm");
  expect(stale).toBeEnabled();
  await act(async () => { transientOwnerLoss(reason); stale.click(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0]).toMatchObject(binding);
  expect(screen.queryByTestId("fleet-chat-binding")).toBeNull();
  expect(screen.queryByTestId("fleet-chat-consent")).toBeNull();
  expect(await screen.findByTestId("fleet-chat-model")).toHaveValue("");
  expect(id("chat-text")).toHaveValue("");
  expect(id("chat-review")).toBeDisabled();
  await review();
  expect(id("chat-consent")).not.toBeChecked();
  expect(id("chat-confirm")).toBeDisabled();
});

function delayNextResponse() {
  let finish: (() => void) | undefined;
  invoke.mockImplementationOnce(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return reply;
  });
  return async () => {
    await waitFor(() => expect(finish).toBeTypeOf("function"));
    return finish!;
  };
}

it.each(["subscription", "vault", "error", "visibility"] as const)("discards a late local chat preview after transient %s loss", async (reason) => {
  await open();
  change("chat-model", first);
  change("chat-text", prompt);
  const getFinish = delayNextResponse();
  await act(async () => { click("chat-review"); });
  const finish = await getFinish();
  await act(async () => { transientOwnerLoss(reason); finish(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0]).toMatchObject(binding);
  expect(screen.queryByTestId("fleet-chat-binding")).toBeNull();
  expect(await screen.findByTestId("fleet-chat-model")).toHaveValue("");
  expect(id("chat-text")).toHaveValue("");
});

it("retains only independently read history and exact withdrawal when an original chat task no longer holds a slot", async () => {
  await open();
  await review();
  click("chat-consent");
  click("chat-confirm");
  await screen.findByText(/Answer available for one collection/);
  const previousHistory = calls("history").length;
  const text = id("chat-history").textContent;
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((task) => task.id === "T-141" ? { ...task, slotHeld: false } : task) })));
  await screen.findByText(/Answer available for one collection/);
  expect(calls("history").length).toBeGreaterThan(previousHistory);
  expect(id("chat-history")).toHaveTextContent(text ?? "");
  expect(screen.queryByTestId("fleet-chat-review")).toBeNull();
  expect(screen.queryByTestId("fleet-chat-model")).toBeNull();
  expect(id("chat-stop")).toBeEnabled();
  click("chat-stop");
  await screen.findByText(/Answer withdrawn/);
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0]).toMatchObject(binding);
  expect(calls("start")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-chat-review")).toBeNull();
});

it("never uses a delayed start acknowledgement after owner loss, but permits fresh readback and withdrawal", async () => {
  await open();
  await review();
  click("chat-consent");
  const getFinish = delayNextResponse();
  await act(async () => { click("chat-confirm"); });
  const finish = await getFinish();
  const previousHistory = calls("history").length;
  await act(async () => { transientOwnerLoss("subscription"); });
  // The already submitted operation may exist. Read it independently under
  // the fresh owner, not from the late start acknowledgement.
  await screen.findByText(/Answer available for one collection/);
  expect(calls("history")).toHaveLength(previousHistory + 1);
  await act(async () => { finish(); });
  expect(calls("history")).toHaveLength(previousHistory + 1);
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-chat-binding")).toBeNull();
  expect(id("chat-history")).not.toHaveTextContent(prompt);
  click("chat-stop");
  await screen.findByText(/Answer withdrawn/);
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0]).toMatchObject(binding);
});

async function expectFreshVisibleChat() {
  expect(screen.queryByTestId("fleet-chat-binding")).toBeNull();
  expect(screen.queryByTestId("fleet-chat-consent")).toBeNull();
  expect(screen.queryByTestId("fleet-chat-confirm")).toBeNull();
  expect(await screen.findByTestId("fleet-chat-model")).toHaveValue("");
  expect(id("chat-text")).toHaveValue("");
  expect(id("chat-limit")).toHaveTextContent("0");
  expect(id("chat-review")).toBeDisabled();
  await review();
  expect(id("chat-consent")).not.toBeChecked();
  expect(id("chat-confirm")).toBeDisabled();
}

it("returns to a fresh local chat review after opening and closing Automation", async () => {
  await open();
  await review();
  click("chat-consent");
  expect(id("chat-consent")).toBeChecked();
  click("automation-open");
  expect(await screen.findByTestId("fleet-automation-modal")).toBeVisible();
  click("automation-close");
  await waitFor(() => expect(screen.queryByTestId("fleet-automation-modal")).toBeNull());
  await expectFreshVisibleChat();
});

it("returns to a fresh local chat review after narrow Back and reopening the same task", async () => {
  worktreeViewport(680);
  await open();
  await review();
  click("chat-consent");
  expect(id("chat-consent")).toBeChecked();
  click("back-to-list");
  expect(fleet.getState().compactDetail).toBe(false);
  click("task-item-T-141");
  expect(fleet.getState().compactDetail).toBe(true);
  await expectFreshVisibleChat();
});

it("keeps the review when the selected task remains visible at both viewport sizes", async () => {
  const viewport = worktreeViewport(701);
  await open();
  await review();
  click("chat-consent");
  act(() => viewport.resize(680));
  expect(fleet.getState().compactDetail).toBe(true);
  expect(id("chat-binding")).toBeVisible();
  expect(id("chat-text")).toHaveValue(prompt);
  expect(id("chat-consent")).toBeChecked();
  act(() => {
    viewport.resize(701);
    viewport.resize(1024);
  });
  expect(id("chat-binding")).toBeVisible();
  expect(id("chat-consent")).toBeChecked();
});
