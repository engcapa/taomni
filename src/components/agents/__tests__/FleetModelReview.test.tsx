import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { validModelRoute } from "../../../lib/orchestration/modelReview";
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
const apiCalls = () => invoke.mock.calls.filter(([name]) => name === command);
const el = (name: string) => screen.getByTestId("fleet-model-" + name);
const native = () => ({ ...modelFixture({ request }, request.generation), previewOnly: false });
const input = (name: string, value: string) => fireEvent.change(el(name), { target: { value } });
const synthetic = "disposable-example-credential";

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=model-review");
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

async function readNative() {
  const pending = native();
  invoke.mockResolvedValueOnce(pending);
  fireEvent.click(el("read"));
  await screen.findByTestId("fleet-model-key");
  return pending;
}

it("uses the actual Fleet entry point without collecting credentials in browser preview", async () => {
  await open();
  fireEvent.click(el("read"));
  expect(await screen.findByTestId("fleet-model-body")).toHaveTextContent("Disposable QA request");
  expect(el("target")).toHaveTextContent("Signed maximum USD 0.25 per request × 3 requests = USD 0.75");
  expect(el("target")).toHaveTextContent("https://api.anthropic.com/v1/messages");
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(screen.queryByTestId("fleet-model-allow")).toBeNull();
  fireEvent.click(el("cancel"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(apiCalls()[1][1].request.answer).toEqual({
    operationId: native().operationId, review: native().review, allow: false,
  });
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  fireEvent.click(el("read"));
  await screen.findByTestId("fleet-model-body");
  act(() => setLocale("zh-CN"));
  expect(el("read")).toHaveTextContent("查看请求与回执");
});

it("binds the key, reviewed body and separately selected route to just one decision", async () => {
  await open();
  const pending = await readNative();
  expect(el("allow")).toBeDisabled();
  expect(el("route-app")).toBeChecked();
  input("key", synthetic);
  fireEvent.click(el("route-manual"));
  input("route-manual-url", "http://u:p@localhost:99");
  expect(el("allow")).toBeDisabled();
  const route = { mode: "custom", url: "socks5h://127.0.0.1:9090" };
  input("route-manual-url", route.url);
  fireEvent.click(el("allow"));
  const cancel = await screen.findByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent(route.url);
  expect(screen.getByTestId("confirm-dialog-message")).not.toHaveTextContent(synthetic);
  await act(async () => { fireEvent.click(cancel); });
  expect(apiCalls()).toHaveLength(1);
  fireEvent.click(el("allow"));
  invoke.mockResolvedValueOnce({ ...request, operationId: pending.operationId, status: "accepted" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("Waiting for delivery");
  expect(apiCalls()[1][1]).toEqual({ request: { ...request, answer: {
    operationId: pending.operationId, review: pending.review, allow: true, route, key: synthetic,
  } } });
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain(synthetic);
  invoke.mockResolvedValueOnce({ ...request, operationId: pending.operationId, status: "cancelRequested" });
  fireEvent.click(el("cancel"));
  expect(await screen.findByText(/Stop requested/)).toBeInTheDocument();
  expect(apiCalls()[2][1].request.answer).not.toHaveProperty("key");
});

it("requires the original target and vault epoch after the confirmation dialog", async () => {
  await open();
  await readNative();
  input("key", synthetic);
  fireEvent.click(el("allow"));
  const revoked = await screen.findByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(revoked);
  expect(apiCalls()).toHaveLength(1);
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  await readNative();
  input("key", synthetic);
  fireEvent.click(el("allow"));
  const stale = await screen.findByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ tasks: fleet.getState().tasks.map((t) => ({ ...t, activeDispatchId: "other" })) }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(stale);
  expect(apiCalls()).toHaveLength(2);
});

it("hides stale or mismatched previews and never treats acceptance as delivery", async () => {
  await open();
  for (const change of [
    { generation: "old" }, { taskId: "different" }, { endpoint: "https://example.invalid" },
    { ceiling: { requestNanoUsd: "3", requests: 3, totalNanoUsd: "10" } },
    { ceiling: { requestNanoUsd: "1", requests: 17, totalNanoUsd: "17" } },
    { body: "untrusted" }, { model: "claude-other" }, { accountAlias: "raw" }, { review: "x" },
  ]) {
    invoke.mockResolvedValueOnce({ ...native(), ...change });
    await act(async () => { fireEvent.click(el("read")); });
    expect(el("status")).toHaveTextContent("No verified receipt");
    expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...native(), expiresAtMs: 1 });
  fireEvent.click(el("read"));
  await screen.findByText(/review expired/);
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  const pending = await readNative();
  input("key", synthetic);
  fireEvent.click(el("allow"));
  invoke.mockResolvedValueOnce({ ...request, operationId: pending.operationId, status: "confirmed" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
});

it("offers only independent read-only plans and protects the store from mixed scopes", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const model = await screen.findByTestId("fleet-request-model");
  fireEvent.change(screen.getByTestId("fleet-new-run-objective"), { target: { value: "read" } });
  fireEvent.click(model);
  expect(screen.getByTestId("fleet-new-run-scope")).toBeDisabled();
  expect(screen.getByTestId("fleet-request-document-edit")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("model.request");
  expect(await fleet.getState().createRunWithTasks({
    projectId: "project", baseRef: "main", objective: "read", leadAgent: "Claude Code",
    allowWrite: true, requestModel: true,
  })).toBe(false);
  fireEvent.change(screen.getByTestId("fleet-new-run-agent"), { target: { value: "Codex" } });
  expect(screen.queryByTestId("fleet-request-model")).toBeNull();
  expect(screen.getByTestId("fleet-new-run-scope")).toBeEnabled();
});

it("never offers an inline credential or path as a persisted proxy", () => {
  for (const url of ["http://user:pw@localhost:80", "ftp://host:42", "http://host/path",
    "http://host:123/?token", "socks5://host", "https://host:0"]) {
    expect(validModelRoute({ mode: "custom", url })).toBe(false);
  }
});

it("only accepts the exact disposable phrase during an explicit no-network exercise", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=model-exercise");
  await open();
  fireEvent.click(el("read"));
  await screen.findByTestId("fleet-model-key");
  input("key", synthetic);
  expect(el("key")).toHaveValue("");
  expect(el("allow")).toBeDisabled();
  input("key", "review-qa-sample");
  fireEvent.click(el("allow"));
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(apiCalls()[1][1].request.answer.exercise).toBe(true);
  expect(apiCalls()[1][1].request.answer).not.toHaveProperty("key");
});

it("projects a Codex text request with no storage or tools and no browser credentials", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=responses-review");
  await open();
  fireEvent.click(el("read"));
  const body = await screen.findByTestId("fleet-model-body");
  expect(body).toHaveTextContent("Disposable Codex request");
  expect(el("target")).toHaveTextContent("https://api.openai.com/v1/responses");
  expect(JSON.parse(body.textContent!)).toMatchObject({ store: false, tools: [], tool_choice: "none" });
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(screen.queryByTestId("fleet-model-allow")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(el("review")).toHaveTextContent("禁用工具并设置 store 为 false");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const agent = await screen.findByTestId("fleet-new-run-agent");
  const model = screen.getByTestId("fleet-request-model");
  fireEvent.click(model);
  expect(model).toBeChecked();
  fireEvent.change(agent, { target: { value: "Codex" } });
  expect(model).not.toBeChecked();
  fireEvent.click(model);
  expect(screen.getByTestId("fleet-request-document-edit")).toBeDisabled();
  expect(screen.getByTestId("fleet-new-run-scope")).toBeDisabled();
  fireEvent.change(agent, { target: { value: "ACP · Gemini" } });
  expect(screen.queryByTestId("fleet-request-model")).toBeNull();
});

it("withholds the credential field for a crossed provider, model, hosted action or malformed message", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=responses-review");
  await open();
  const original = native();
  const body = JSON.parse(original.body);
  for (const change of [
    { provider: "claude-code" }, { provider: undefined }, { model: "claude-example" },
    { endpoint: "https://api.anthropic.com/v1/messages" }, { beta: "beta" },
    ...[{ store: true }, { stream: false }, { max_output_tokens: 65537 }, { tool_choice: "auto" },
      { previous_response_id: "resp_1" }, { reasoning: { encrypted: true } }, { tools: [{ type: "web_search" }] },
      { input: [{ type: "message", role: "user", content: [{ type: "input_image", text: "opaque" }] }] },
    ].map((values) => ({ body: JSON.stringify({ ...body, ...values }) })),
  ]) {
    invoke.mockResolvedValueOnce({ ...original, ...change });
    await act(async () => { fireEvent.click(el("read")); });
    expect(el("status")).toHaveTextContent("No verified receipt");
    expect(screen.queryByTestId("fleet-model-key")).toBeNull();
    expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  }
  await readNative();
  input("key", synthetic);
  fireEvent.click(el("allow"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("api.openai.com");
  const calls = apiCalls().length;
  const stale = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ tasks: fleet.getState().tasks.map((task) => ({ ...task, agentId: "Claude Code" })) }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(stale);
  expect(apiCalls()).toHaveLength(calls);
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
});

it("rescinds a pending Codex approval when its extra capability is withdrawn", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=responses-review");
  await open();
  await readNative();
  input("key", synthetic);
  act(() => fleet.setState({ capabilities: ["model.review", "run.tools", "run.plan"] }));
  expect(screen.queryByTestId("fleet-model-review")).toBeNull();
  expect(await fleet.getState().createRunWithTasks({
    projectId: "project", baseRef: "main", objective: "read", leadAgent: "Codex",
    allowWrite: false, requestModel: true,
  })).toBe(false);
  expect(apiCalls()).toHaveLength(1);
});
