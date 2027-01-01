import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider, confirmAppDialog } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { modelFixture } from "../../../stubs/commands/orchestrationAccounts";
import { deepSeekView } from "../../../stubs/commands/orchestrationDeepSeek";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const calls = () => invoke.mock.calls.filter(([name]) => name === "orchestration_model_review");
const native = () => ({ ...modelFixture({ request }, request.generation), previewOnly: false });
const el = (name: string) => screen.getByTestId("fleet-model-" + name);
const confirm = "confirm-dialog-confirm";
const synthetic = "disposable-example-credential";

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(fixture = "model-review") {
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-model-read");
}

async function read(ticket: unknown = native()) {
  invoke.mockResolvedValueOnce(ticket);
  await act(async () => { fireEvent.click(el("read")); });
  return el("key") as HTMLInputElement;
}

async function approve(field: HTMLInputElement) {
  fireEvent.change(field, { target: { value: synthetic } });
  await act(async () => { fireEvent.click(el("allow")); });
  return screen.getByTestId(confirm);
}

async function rejected(field: HTMLInputElement, saved: HTMLElement) {
  await act(async () => { fireEvent.click(saved); });
  expect(calls()).toHaveLength(1);
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  expect(field.value).toBe("");
}

it.each(["hide", "vault", "transition", "window", "capability", "selection", "subscription",
  "revision", "scope", "slot", "parent", "dispatch", "run"])(
  "revokes an open decision even if %s is restored before React renders", async (change) => {
    await open(change === "capability" || change === "revision" ? "responses-review" : "model-review");
    const field = await read();
    const saved = await approve(field);
    const before = fleet.getState();
    await act(async () => {
      if (change === "hide") {
        const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
        document.dispatchEvent(new Event("visibilitychange"));
        hidden.mockReturnValue(false);
        document.dispatchEvent(new Event("visibilitychange"));
      }
      if (change === "vault") vault.setState({ state: "empty" });
      if (change === "transition") vault.setState({ transitionPending: true });
      if (change === "window") fleet.setState({ windowLabel: "other" });
      if (change === "capability") fleet.setState({ capabilities: ["model.review"] });
      if (change === "selection") fleet.setState({ selectedTaskId: "T-142" });
      if (change === "subscription") fleet.setState({ subscriptionId: null });
      if (change === "run") fleet.setState({ runs: before.runs.map((r) => ({ ...r, state: "frozen" })) });
      fleet.setState({ tasks: before.tasks.map((task) => {
        if (change === "dispatch" && task.id === "T-142") return { ...task, activeDispatchId: request.dispatchId };
        if (task.id !== "T-141") return task;
        if (change === "revision") return { ...task, revision: "7" };
        if (change === "scope") return { ...task, requestedScope: [...task.requestedScope!, "worktree:write"] };
        if (change === "slot") return { ...task, slotHeld: false };
        if (change === "parent") return { ...task, parentTaskId: "T-142" };
        return task;
      }) });
      vault.setState({ state: "unlocked", transitionPending: false });
      fleet.setState(before);
      fireEvent.click(saved);
    });
    await rejected(field, saved);
    expect(el("read")).toBeEnabled();
    expect(await read()).toHaveValue("");
    expect(el("allow")).toBeDisabled();
  },
);

it.each(["field", "autofill", "proxy"])("discards consent if %s changes during the modal", async (change) => {
  await open();
  const field = await read();
  const saved = await approve(field);
  if (change === "field") fireEvent.change(field, { target: { value: synthetic + "-different" } });
  if (change === "autofill") field.value = synthetic + "-different";
  if (change === "proxy") fireEvent.click(el("route-direct"));
  await rejected(field, saved);
  expect(el("status")).toHaveAttribute("role", "alert");
});

it("checks Core's full graphic ASCII range and refuses a silent replacement before opening", async () => {
  await open();
  const ticket = native();
  const beta = "beta-example-2026";
  const field = await read({ ...ticket, beta, body: ticket.body.replace("Disposable QA request", synthetic) });
  expect(field).toHaveAccessibleName(/16–512 visible ASCII/);
  act(() => setLocale("zh-CN"));
  expect(field).toHaveAccessibleName(/16–512 个可见 ASCII/);
  for (const value of ["A".repeat(15), "A".repeat(513), synthetic + " ", synthetic + "中", synthetic + "\u007f", beta, synthetic]) {
    fireEvent.change(field, { target: { value } });
    expect(el("allow")).toBeDisabled();
  }
  for (const value of ["!~".repeat(8), "~".repeat(512)]) {
    fireEvent.change(field, { target: { value } });
    expect(el("allow")).toBeEnabled();
  }
  field.value = synthetic + " ";
  await act(async () => { fireEvent.click(el("allow")); });
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(calls()).toHaveLength(1);
  expect(el("allow")).toBeDisabled();
});

it("expires the modal and wipes the detached field without waiting for a click", async () => {
  await open();
  vi.useFakeTimers();
  const field = await read({ ...native(), expiresAtMs: Date.now() + 5000 });
  const saved = await approve(field);
  await act(async () => { await vi.advanceTimersByTimeAsync(5001); });
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(screen.getByText(/review expired/)).toBeInTheDocument();
  await rejected(field, saved);
});

it("keeps a current draft through a regular subscription refresh and unrelated capability changes", async () => {
  await open();
  const ticket = native();
  const field = await read(ticket);
  const saved = await approve(field);
  const { capabilities, tasks } = fleet.getState();
  await act(async () => { await fleet.getState().refresh(); });
  act(() => fleet.setState({ subscriptionId: "renewed", capabilities: [...capabilities, "model.geminiDialog"],
    tasks: tasks.map((task) => ({ ...task, updatedAtMs: task.updatedAtMs + 500 })) }));
  expect(screen.getByTestId(confirm)).toBe(saved);
  expect(el("key")).toBe(field);
  invoke.mockResolvedValueOnce({ ...request, operationId: ticket.operationId, status: "accepted" });
  await act(async () => { fireEvent.click(saved); fireEvent.click(saved); });
  expect(calls()).toHaveLength(2);
  expect(calls()[1][1]).toEqual({ request: { ...request, answer: {
    operationId: ticket.operationId, review: ticket.review, allow: true, route: { mode: "settings" }, key: synthetic,
  } } });
  expect(field.value).toBe("");
  expect(el("status")).toHaveTextContent("Waiting for delivery");
});

it("does not restore a pending request from before a transient Vault loss", async () => {
  await open();
  let release!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { release = resolve; }));
  fireEvent.click(el("read"));
  act(() => {
    vault.setState({ requiresUnlock: true });
    vault.setState({ requiresUnlock: false });
  });
  expect(el("read")).toBeEnabled();
  const field = await read();
  const saved = await approve(field);
  await act(async () => release({ ...native(), body: "wrong payload" }));
  expect(el("key")).toBe(field);
  expect(screen.getByTestId(confirm)).toBe(saved);
  expect(calls()).toHaveLength(2);
});

it("withdraws only the queued decision when the original Codex task is deselected", async () => {
  await open("responses-review");
  const field = await read();
  let first!: Promise<boolean>;
  await act(async () => { first = confirmAppDialog({ message: "Unrelated decision" }); });
  const saved = await approve(field);
  act(() => fleet.getState().selectTask("T-142"));
  expect(field.value).toBe("");
  expect(screen.getByTestId(confirm)).toBe(saved);
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Unrelated decision");
  await act(async () => { fireEvent.click(saved); });
  expect(await first).toBe(true);
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(calls()).toHaveLength(1);
});

it("withholds secret entry without an unlocked Vault and restores only a fresh review", async () => {
  await open();
  act(() => vault.setState({ state: "empty" }));
  expect(screen.queryByTestId("fleet-model-review")).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  expect(el("read")).toBeEnabled();
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  expect(calls()).toHaveLength(0);
});

it("allows a released owner turn to read its result but never collect a new key", async () => {
  await open("deepseek-result");
  const expires = Date.now() + 120000;
  const pending = { ...deepSeekView(request, request.generation, false, expires), previewOnly: false };
  invoke.mockResolvedValueOnce(pending);
  await act(async () => { fireEvent.click(el("read")); });
  expect(el("status")).toHaveAttribute("role", "alert");
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  invoke.mockResolvedValueOnce(deepSeekView(request, request.generation, true, expires));
  await act(async () => { fireEvent.click(el("read")); });
  expect(screen.getByTestId("fleet-deepseek-answer")).toHaveTextContent("Disposable answer");
  expect(calls().every(([, args]) => !args.request.answer)).toBe(true);
});

it("rejects embedded credentials and pins only the reviewed proxy and public request", async () => {
  await open();
  for (const unexpected of [{ key: synthetic }, { route: { mode: "settings", url: "http://localhost" } },
    { route: { mode: "custom", url: "http://localhost", key: synthetic } }]) {
    invoke.mockResolvedValueOnce({ ...native(), ...unexpected });
    await act(async () => { fireEvent.click(el("read")); });
    expect(screen.queryByTestId("fleet-model-key")).toBeNull();
    expect(screen.queryByTestId("fleet-model-body")).toBeNull();
    expect(el("status")).toHaveAttribute("role", "alert");
  }
  const source = native();
  const { operationId, review } = source;
  const field = await read(source);
  source.route.mode = "direct";
  source.review = "b".repeat(64);
  source.operationId = "20000000-0000-4000-8000-000000000000";
  source.ceiling.requestNanoUsd = "999999999";
  const saved = await approve(field);
  expect(el("route-app")).toBeChecked();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("USD 0.25 per request");
  invoke.mockResolvedValueOnce({ ...request, operationId, status: "accepted" });
  await act(async () => { fireEvent.click(saved); });
  expect(calls().at(-1)?.[1].request.answer).toEqual({
    operationId, review, allow: true, key: synthetic, route: { mode: "settings" },
  });
  expect(field.value).toBe("");
});

it("cannot clear or decide a newer approval when a prior submission finishes late", async () => {
  await open();
  const first = native();
  const field = await read(first);
  const old = await approve(field);
  let settle!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { settle = resolve; }));
  await act(async () => { fireEvent.click(old); });
  expect(field.value).toBe("");
  act(() => vault.setState((s) => ({ securityEpoch: s.securityEpoch + 1 })));
  const fresh = await read({ ...native(), operationId: "20000000-0000-4000-8000-000000000000", review: "f".repeat(64) });
  const next = await approve(fresh);
  await act(async () => {
    settle({ ...request, operationId: first.operationId, status: "accepted" });
    fireEvent.click(old);
  });
  expect(calls()).toHaveLength(3);
  expect(screen.getByTestId(confirm)).toBe(next);
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(el("allow")).toHaveFocus();
  expect(el("key")).toBe(fresh);
  expect(el("allow")).toBeEnabled();
  await act(async () => { fireEvent.click(el("cancel")); });
  expect(fresh.value).toBe("");
  expect(calls().at(-1)?.[1].request.answer).toEqual({
    allow: false, operationId: "20000000-0000-4000-8000-000000000000", review: "f".repeat(64),
  });
});
