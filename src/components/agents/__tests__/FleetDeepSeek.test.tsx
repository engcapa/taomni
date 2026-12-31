import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { deepSeekCapability } from "../../../lib/orchestration/deepSeekReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { deepSeekView } from "../../../stubs/commands/orchestrationDeepSeek";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const url = window.location.href;
const locale = getLocale();
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const command = "orchestration_model_review";
const click = (id: string) => fireEvent.click(screen.getByTestId(id));
const change = (id: string, value: string) => fireEvent.change(screen.getByTestId(id), { target: { value } });
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const result = "fleet-deepseek-answer";
const read = "fleet-model-read";
const confirm = "confirm-dialog-confirm";
const calls = () => invoke.mock.calls.filter(([name]) => name === command);
const replies = () => calls().filter(([, args]) => !!args.request.report);
const preview = () => deepSeekView(request, request.generation, false, Date.now() + 120_000);

beforeEach(() => {
  setLocale("en");
  vault.setState({ state: "unlocked", requiresUnlock: false, transitionPending: false });
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

async function open(mode = "deepseek-result") {
  window.history.replaceState({}, "", "/?fleetFixture=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
}

async function plan() {
  await open("deepseek-review");
  click("agents-dispatch-open");
  await screen.findByTestId("fleet-new-run-agent");
  change("fleet-new-run-project", "fixture");
  change("fleet-new-run-agent", "DeepSeek API");
  change("fleet-new-run-objective", "Check this public question");
}

it("offers an explicit personal API account distinct from the terminal preset", async () => {
  await open();
  click("fleet-settings-btn");
  await screen.findByTestId("fleet-login-provider");
  change("fleet-login-provider", "deepseek");
  expect(screen.getByTestId("fleet-deepseek-account")).toHaveTextContent("signed DeepSeek API account");
  click("fleet-login-read");
  expect(await screen.findByTestId("fleet-login-active")).toHaveTextContent("e".repeat(16));
  expect(screen.getByTestId("fleet-login")).toHaveTextContent("USD 0.03");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("fleet-deepseek-account")).toHaveTextContent("独立登录");
  act(() => fleet.setState((s) => ({ capabilities: s.capabilities.filter((name) => name !== deepSeekCapability) })));
  absent("fleet-deepseek-account");
  absent("fleet-login-active");
  expect(screen.getByTestId("fleet-login-provider")).toHaveValue("claude-code");
});

it("requires the checkbox and clears plan approval after the original subscription changes", async () => {
  await plan();
  expect(screen.getByTestId("fleet-deepseek-plan")).toHaveTextContent("Thinking, tools and follow-ups are disabled");
  expect(screen.getByTestId("fleet-new-run-submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-new-run-scope")).toBeDisabled();
  click("fleet-request-model");
  expect(screen.getByTestId("fleet-new-run-submit")).toBeEnabled();
  change("fleet-new-run-objective", "credential sk-not-a-key");
  expect(screen.getByTestId("fleet-new-run-submit")).toBeDisabled();
  change("fleet-new-run-objective", "Only a public question");
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("model.request");
  click("fleet-new-run-submit");
  const approval = await screen.findByTestId("fleet-approve-model");
  expect(approval).not.toBeChecked();
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  fireEvent.click(approval);
  expect(screen.getByTestId("fleet-plan-approve")).toBeEnabled();
  const { subscriptionId, capabilities } = fleet.getState();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(screen.getByTestId("fleet-approve-model")).not.toBeChecked();
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  act(() => fleet.setState({ subscriptionId }));
  expect(screen.getByTestId("fleet-approve-model")).not.toBeChecked();
  click("fleet-approve-model");
  expect(screen.getByTestId("fleet-plan-approve")).toBeEnabled();
  act(() => fleet.setState({ capabilities: capabilities.filter((name) => name !== deepSeekCapability) }));
  absent("fleet-approve-model");
  act(() => fleet.setState({ capabilities }));
  expect(screen.getByTestId("fleet-approve-model")).not.toBeChecked();
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(calls()).toHaveLength(0);
});

it("keeps a selected plan stale after a capability has been removed and restored", async () => {
  await plan();
  click("fleet-request-model");
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((name) => name !== deepSeekCapability) }));
  act(() => fleet.setState({ capabilities }));
  expect(screen.getByTestId("fleet-deepseek-plan")).toHaveTextContent("has changed");
  expect(screen.getByTestId("fleet-new-run-submit")).toBeDisabled();
  absent("fleet-request-model");
});

it("does not expose credentials, a send action, tools or a successful denial in browser preview", async () => {
  await open("deepseek-review");
  click(read);
  const body = await screen.findByTestId("fleet-model-body");
  const info = screen.getByTestId("fleet-model-target");
  expect(info).toHaveTextContent("https://api.deepseek.com/chat/completions");
  expect(info).toHaveTextContent("USD 0.03");
  expect(JSON.parse(body.textContent!)).toEqual({
    model: "deepseek-flash", messages: [{ role: "user", content: "Disposable API objective" }],
    stream: false, thinking: { type: "disabled" }, max_tokens: 256,
  });
  absent("fleet-model-key");
  absent("fleet-model-allow");
  absent("fleet-gemini-context");
  click("fleet-model-cancel");
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(calls()[1][1].request).toEqual({ ...request, answer: {
    allow: false, operationId: preview().operationId, review: "d".repeat(64),
  } });
  absent("fleet-model-body");
});

it("renders inert localized text without carrying it into a new question or decision", async () => {
  await open();
  click(read);
  const answer = await screen.findByTestId(result);
  expect(answer).toHaveAccessibleName("DeepSeek answer");
  expect(answer.textContent).toBe("Disposable answer. <strong>Plain text only</strong>");
  expect(answer.querySelector("strong")).toBeNull();
  absent("fleet-gemini-answer");
  absent("fleet-gemini-prepare");
  absent("fleet-model-key");
  act(() => setLocale("zh-CN"));
  expect(answer).toHaveAccessibleName("DeepSeek 回答");
  expect(screen.getByTestId("fleet-deepseek-help")).toHaveTextContent("已关闭深度思考");
  click("fleet-deepseek-fail");
  await screen.findByTestId(confirm);
  click("confirm-dialog-cancel");
  expect(screen.getByTestId(result)).toBe(answer);
  expect(replies()).toHaveLength(0);
});

it.each(["capability", "subscription", "revision", "epoch", "empty", "locked", "owner"] as const)(
  "withdraws an open confirmation on %s change before reporting", async (reason) => {
    await open();
    click(read);
    await screen.findByTestId(result);
    click("fleet-deepseek-accept");
    await screen.findByTestId(confirm);
    act(() => {
      if (reason === "capability") fleet.setState((s) => ({ capabilities: s.capabilities.filter((c) => c !== deepSeekCapability) }));
      if (reason === "subscription") fleet.setState({ subscriptionId: "another" });
      if (reason === "revision") fleet.setState((s) => ({
        tasks: s.tasks.map((item) => item.id === "T-141" ? { ...item, revision: "5" } : item),
      }));
      if (reason === "epoch") vault.setState((s) => ({ securityEpoch: s.securityEpoch + 1 }));
      if (reason === "empty" || reason === "locked") vault.setState({ state: reason });
      if (reason === "owner") fleet.setState({ windowLabel: "detached" });
    });
    await waitFor(() => absent(confirm));
    absent(result);
    expect(replies()).toHaveLength(0);
  },
);

it.each([false, true])("requires the exact operation and outcome before reporting acceptance %s", async (accepted) => {
  await open();
  click(read);
  await screen.findByTestId(result);
  click(accepted ? "fleet-deepseek-accept" : "fleet-deepseek-fail");
  await screen.findByTestId(confirm);
  const receipt = { ...request, operationId: preview().operationId, review: "b".repeat(64), taskId: "T-141" };
  invoke.mockResolvedValueOnce({ ...receipt, status: "reportAccepted", outcome: accepted ? "succeeded" : "failed" });
  click(confirm);
  await waitFor(() => expect(screen.getByTestId("fleet-model-status")).toHaveTextContent(
    accepted ? "Success report" : "Failure report"));
  expect(replies()).toHaveLength(1);
  expect(replies()[0][1]).toEqual({ request: { ...request, report: {
    operationId: receipt.operationId, taskId: "T-141", review: receipt.review, revision: "4", accepted, confirmed: true,
  } } });
  expect(JSON.stringify(replies())).not.toContain("Disposable answer");
  absent(result);
});

it("clears a lost report without retrying the write", async () => {
  await open();
  click(read);
  await screen.findByTestId(result);
  click("fleet-deepseek-fail");
  await screen.findByTestId(confirm);
  click(confirm);
  await waitFor(() => expect(screen.getByTestId("fleet-model-status")).toHaveTextContent("could not be verified"));
  absent(result);
  expect(replies()).toHaveLength(1);
});

it("aborts an outgoing decision and destroys the original key field on lock", async () => {
  await open("deepseek-review");
  const pending = { ...preview(), previewOnly: undefined } as Record<string, unknown>;
  delete pending.previewOnly;
  invoke.mockResolvedValueOnce(pending);
  click(read);
  const field = await screen.findByTestId("fleet-model-key");
  change("fleet-model-key", "temporary-test-key");
  click("fleet-model-allow");
  await screen.findByTestId(confirm);
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  await waitFor(() => absent(confirm));
  absent("fleet-model-key");
  expect(field.isConnected).toBe(false);
  expect(field).toHaveValue("");
  expect(JSON.stringify(calls())).not.toContain("temporary-test-key");
  expect(calls()).toHaveLength(1);
});

it.each(["en", "zh-CN"] as const)("shows the signed stream and clears its rejected preview in %s", async (language) => {
  setLocale(language);
  await open("deepseek-review&deepSeekTransport=stream");
  click(read);
  const body = await screen.findByTestId("fleet-model-body");
  const info = screen.getByTestId("fleet-model-progress");
  expect(info).toHaveTextContent(language === "en" ? "final token counts" : "最终用量");
  expect(info).toHaveTextContent(language === "en" ? "CLI receives a receipt only" : "CLI 仅收到回执");
  expect(JSON.parse(body.textContent!)).toEqual({
    model: "deepseek-flash", messages: [{ role: "user", content: "Disposable API objective" }],
    stream: true, stream_options: { include_usage: true }, thinking: { type: "disabled" }, max_tokens: 256,
  });
  absent("fleet-model-key");
  absent("fleet-model-allow");
  absent("fleet-gemini-context");
  absent(result);
  click("fleet-model-cancel");
  await screen.findByTestId("fleet-model-status");
  absent("fleet-model-progress");
  absent("fleet-model-body");
  expect(calls()[1][1].request.answer.allow).toBe(false);
});

it.each(["finish", "changed", "regressed", "lock", "account"])("keeps stream output private across %s", async (action) => {
  await open("deepseek-review&deepSeekTransport=progress");
  let reads = 0;
  const expires = Date.now() + 90_000;
  invoke.mockImplementation(async (name, args) => {
    if (name !== command) return invokeOrchestration(name, args);
    if (++reads === 1) return deepSeekView(request, request.generation, false, expires, "progress");
    if (action === "regressed") {
      return { ...deepSeekView(request, request.generation, false, expires, "progress"), verifiedBytes: 219 };
    }
    return { ...deepSeekView(request, request.generation, true, expires), revision: action === "changed" ? "5" : "4" };
  });
  click(read);
  expect(await screen.findByTestId("fleet-model-progress")).toHaveTextContent("Checked 352 bytes from DeepSeek");
  absent("fleet-model-body");
  absent("fleet-model-key");
  absent(result);
  if (action === "lock" || action === "account") {
    act(() => {
      if (action === "lock") vault.setState({ state: "locked", requiresUnlock: true });
      else fleet.setState({ subscriptionId: "different-owner" });
    });
    absent("fleet-model-progress");
    expect(reads).toBe(1);
  } else if (action === "finish") {
    expect(await screen.findByTestId(result, {}, { timeout: 5000 })).toHaveTextContent("Disposable answer");
    absent("fleet-model-progress");
  } else {
    await screen.findByTestId("fleet-model-stale", {}, { timeout: 5000 });
    absent(result);
  }
  expect(calls().every(([, args]) => !args.request.answer && !args.request.report)).toBe(true);
});

it("removes the ephemeral key and pending stream approval on Vault lock", async () => {
  await open("deepseek-review");
  const pending = { ...deepSeekView(request, request.generation, false, Date.now() + 120_000, "stream") } as Record<string, unknown>;
  delete pending.previewOnly;
  invoke.mockResolvedValueOnce(pending);
  click(read);
  const key = await screen.findByTestId("fleet-model-key");
  change("fleet-model-key", "temporary-stream-key");
  click("fleet-model-allow");
  await screen.findByTestId(confirm);
  expect(screen.getAllByText(/final token counts/).length).toBeGreaterThanOrEqual(2);
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  await waitFor(() => absent(confirm));
  expect(key.isConnected).toBe(false);
  expect(key).toHaveValue("");
  expect(calls()).toHaveLength(1);
  expect(JSON.stringify(calls())).not.toContain("temporary-stream-key");
});
