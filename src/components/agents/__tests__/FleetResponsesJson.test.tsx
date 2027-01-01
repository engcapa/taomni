import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { validReport, type ModelPreview, type ModelReport } from "../../../lib/orchestration/modelReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { modelFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_model_review";
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const target = { ...request, taskId: "T-141", agentId: "Codex" };
const calls = () => invoke.mock.calls.filter(([name]) => name === command);
const el = (name: string) => screen.getByTestId("fleet-model-" + name);
const missing = (name: string) => expect(screen.queryByTestId("fleet-model-" + name)).toBeNull();
const key = "not-a-live-credential";
const capability = "model.responsesJson";
const preview = () => ({ ...modelFixture({ request }, request.generation), previewOnly: false } as ModelPreview);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=responses-review&responsesJson=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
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
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-model-read");
}

async function prepare() {
  await open();
  const pending = preview();
  invoke.mockResolvedValueOnce(pending);
  fireEvent.click(el("read"));
  fireEvent.change(await screen.findByTestId("fleet-model-key"), { target: { value: key } });
  fireEvent.click(el("allow"));
  expect(await screen.findByTestId("confirm-dialog-cancel")).toHaveFocus();
  return pending;
}

it("requires a separate single request, a canonical body, no streaming and an exact bounded ticket", () => {
  const original = preview();
  expect(validReport(original, target)).toBe(true);
  const body = JSON.parse(original.body);
  for (const patch of [
    { codexTransport: undefined }, { codexTransport: "stream" }, { beta: "x" },
    { responseStream: undefined }, { responseStream: true }, { verifiedBytes: 1 }, { verifiedBytes: undefined },
    { ceiling: null }, { ceiling: { ...original.ceiling, requests: 2, totalNanoUsd: "500000000" } },
    { ceiling: { ...original.ceiling, token: "hidden" } }, { key: "foreign" },
    { contextReview: "a".repeat(64) }, { route: { mode: "settings", url: "https://other.invalid" } },
    { availabilityCheck: undefined }, { exercise: true, previewOnly: false },
    { body: original.body.replace('"stream":false', '"stream":true,"stream":false') },
    ...[{ stream: true }, { store: true }, { max_output_tokens: 8193 }, { previous_response_id: "resp_other" },
      { tools: [{}] }, { tool_choice: "auto" }].map((v) => ({ body: JSON.stringify({ ...body, ...v }) })),
  ]) {
    expect(validReport({ ...original, ...patch } as ModelReport, target), JSON.stringify(patch)).toBe(false);
  }
  const { body: _, route: _r, beta: _b, ...base } = original;
  const sending = { ...base, status: "sending" } as const;
  expect(validReport(sending, target)).toBe(true);
  const { codexTransport: _mode, ...undeclared } = sending;
  expect(validReport(undeclared, target)).toBe(false);
  expect(validReport({ ...sending, status: "confirmed" }, target)).toBe(false);
  expect(validReport(original, { ...target, agentId: "Claude Code" })).toBe(false);
});

it("shows an all-in price and complete-response disclosure in both languages without browser credentials", async () => {
  await open();
  fireEvent.click(el("read"));
  expect(await screen.findByTestId("fleet-model-json")).toHaveTextContent("one complete JSON response");
  expect(el("target")).toHaveTextContent("USD 0.25 for one request");
  expect(JSON.parse(el("body").textContent!)).toMatchObject({ stream: false, store: false, tools: [] });
  missing("progress");
  missing("key");
  missing("allow");
  act(() => setLocale("zh-CN"));
  expect(el("json")).toHaveTextContent("答复不完整仍可能收费");
  fireEvent.click(el("cancel"));
  await screen.findByTestId("fleet-model-status");
  missing("body");
  missing("json");
  expect(calls()[1][1].request.answer).toEqual({
    operationId: preview().operationId, review: preview().review, allow: false,
  });
});

it("adds explicit consent only after the original confirmation and removes the credential while waiting", async () => {
  const pending = await prepare();
  const message = screen.getByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("complete JSON response");
  expect(message).toHaveTextContent("may still be charged");
  expect(message).not.toHaveTextContent(key);
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(calls()).toHaveLength(1);
  expect(el("allow")).toHaveFocus();
  fireEvent.click(el("allow"));
  const reply = { ...request, operationId: pending.operationId };
  invoke.mockResolvedValueOnce({ ...reply, status: "accepted" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  await screen.findByTestId("fleet-model-status");
  expect(el("json")).toHaveTextContent("Waiting for the complete response");
  missing("key");
  missing("progress");
  missing("body");
  expect(JSON.stringify(fleet.getState())).not.toContain(key);
  expect(calls()[1][1]).toEqual({ request: { ...request, answer: {
    operationId: pending.operationId, review: pending.review, allow: true, approveBufferedResponse: true,
    route: { mode: "settings" }, key,
  } } });
  invoke.mockResolvedValueOnce({ ...reply, status: "cancelRequested" });
  fireEvent.click(el("cancel"));
  await screen.findByText(/Stop requested/);
  expect(calls()[2][1].request.answer).toEqual({ operationId: pending.operationId, review: pending.review, allow: false });
});

it.each(["revision", "capability", "vault"])("interrupts the pending decision on a %s change", async (event) => {
  await prepare();
  const saved = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => {
    if (event === "vault") vault.setState({ requiresUnlock: true });
    if (event === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== capability) });
    if (event === "revision") fleet.setState({
      tasks: fleet.getState().tasks.map((t) => t.id === target.taskId ? { ...t, revision: "922" } : t),
    });
  });
  fireEvent.click(saved);
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(calls()).toHaveLength(1);
  missing("key");
  missing("json");
  missing("body");
});

it("rejects a late response after losing the specific capability even while legacy Codex remains enabled", async () => {
  await open();
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(el("read"));
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== capability) }));
  await act(async () => { finish(preview()); });
  missing("key");
  missing("body");
  invoke.mockResolvedValueOnce(preview());
  fireEvent.click(el("read"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  missing("json");
  missing("key");
});

it("binds the disposable confirmation to its preview and never includes a credential on a practice command", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=responses-review&responsesJson=1&practice=1");
  await open();
  fireEvent.click(el("read"));
  const field = await screen.findByTestId("fleet-model-key");
  fireEvent.change(field, { target: { value: key } });
  expect(field).toHaveValue("");
  expect(el("allow")).toBeDisabled();
  fireEvent.change(field, { target: { value: "review-qa-sample" } });
  fireEvent.click(el("allow"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("No automatic retry");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(calls()[1][1].request.answer).toEqual({
    operationId: preview().operationId, review: preview().review, allow: true,
    approveBufferedResponse: true, exercise: true, route: { mode: "settings" },
  });
  expect(JSON.stringify(calls())).not.toContain(key);
  missing("json");
  missing("key");
});
