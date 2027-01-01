import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { validReport, streamUpdate, type ModelReport, type ModelTicket } from "../../../lib/orchestration/modelReview";
import { streamFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_model_review";
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const el = (id: string) => screen.getByTestId(id);
const click = (id: string) => fireEvent.click(el(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const refresh = () => click("fleet-model-read");
const calls = () => invoke.mock.calls.filter(([name]) => name === command);


const fixture = () => streamFixture({ request }, request.generation, {});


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
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode: string) {
  window.history.replaceState({}, "", "/?fleetFixture=gemini-review&geminiStream=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-model-read");
}


const endpoint = "https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:streamGenerateContent?alt=sse";
const target = { ...request, taskId: "T-141", agentId: "ACP · Gemini" };

async function progress(mode: string) {
  await open(mode);
  refresh();
  await screen.findByTestId("fleet-model-progress");
}

it("shows a single signed streaming destination and never claims the worker gets partial text", async () => {
  await progress("preview");
  expect(el("fleet-model-target")).toHaveTextContent(endpoint);
  expect(el("fleet-model-target")).toHaveTextContent("USD 0.02");
  expect(el("fleet-model-progress")).toHaveTextContent("worker receives a receipt");
  expect(el("fleet-model-body")).toHaveTextContent("Disposable Gemini objective");
  expect(JSON.parse(el("fleet-model-body").textContent!)).not.toHaveProperty("stream");
  absent("fleet-model-allow");
  absent("fleet-model-key");
  absent("fleet-gemini-answer");
  act(() => setLocale("zh-CN"));
  expect(el("fleet-model-progress")).toHaveTextContent("工作进程只收到回执");
  click("fleet-model-cancel");
  await screen.findByTestId("fleet-model-status");
  expect(calls().at(-1)?.[1].request.answer.allow).toBe(false);
  absent("fleet-gemini-accept");
});

it("stops progress on a regressed count and only refreshes on request", async () => {
  await progress("regressed");
  expect(el("fleet-model-progress")).toHaveTextContent("4096 bytes checked");
  expect(el("fleet-model-progress")).toHaveTextContent("Partial text stays private");
  absent("fleet-model-body");
  absent("fleet-gemini-answer");
  await screen.findByTestId("fleet-model-stale", {}, { timeout: 3500 });
  expect(el("fleet-model-progress")).toHaveTextContent("4096 bytes checked");
  expect(calls().every(([, args]) => !args.request.answer)).toBe(true);
  refresh();
  await screen.findByTestId("fleet-model-progress");
  absent("fleet-model-stale");
  act(() => setLocale("zh-CN"));
  expect(el("fleet-model-progress")).toHaveTextContent("暂不显示片段");
});

it("rejects any change of stream method, origin, query, provisional content or byte ceiling", async () => {
  await open("preview");
  const ticket = fixture() as ModelTicket;
  expect(validReport(ticket as ModelReport, target)).toBe(true);
  for (const patch of [
    { endpoint: endpoint.replace("?alt=sse", "") }, { endpoint: endpoint + "&key=private" },
    { endpoint: endpoint.replace("googleapis", "example") }, { endpoint: endpoint.replace("streamG", "g") },
    { responseStream: false }, { responseStream: undefined }, { verifiedBytes: 1 }, { key: "private" },
    { candidate: "provisional" }, { extra: null }, { responseId: "raw" }, { provider: "codex" },
  ]) expect(validReport({ ...ticket, ...patch } as ModelReport, target)).toBe(false);
  const previous = { ...ticket, status: "sending", verifiedBytes: 100 } as Record<string, unknown>;
  for (const k of ["body", "route", "beta"]) delete previous[k];
  expect(validReport(previous as ModelReport, target)).toBe(true);
  for (const patch of [{ text: "private" }, { reply: true }, { verifiedBytes: 8388609 }, { verifiedBytes: -1 }]) {
    expect(validReport({ ...previous, ...patch } as ModelReport, target)).toBe(false);
  }
});

it("ties the owner response to the same account, operation and approved model", async () => {
  await open("reading");
  const previous = fixture() as ModelTicket;
  const next = { ...request, operationId: previous.operationId, status: "geminiResult" as const,
    taskId: target.taskId, provider: "google-gemini" as const, accountAlias: previous.accountAlias, model: previous.model,
    expiresAtMs: Date.now() + 20000, revision: "4", review: "f".repeat(64), text: "Reviewed whole answer" };
  expect(streamUpdate(previous, next, target)).toBe(true);
  for (const patch of [
    { accountAlias: "d".repeat(16) }, { operationId: crypto.randomUUID() }, { review: previous.review },
    { model: "gemini-different" }, { revision: "0" }, { taskId: "changed" }, { expiresAtMs: Date.now() },
  ]) expect(streamUpdate(previous, { ...next, ...patch }, target)).toBe(false);
  const waiting = { ...request, operationId: previous.operationId, status: "awaitingGeminiIdle" as const };
  expect(streamUpdate(previous, waiting, target)).toBe(true);
  expect(streamUpdate(previous, { ...waiting, operationId: crypto.randomUUID() }, target)).toBe(false);
  expect(streamUpdate(previous, { ...waiting, text: "early" } as ModelReport, target)).toBe(false);
});

it.each(["complete", "waiting", "revision", "lock"])("monitors the original run without another send on %s", async (mode) => {
  await open("reading");
  const row = fixture() as ModelTicket;
  let reads = 0;
  invoke.mockImplementation(async (name, args) => {
    if (name !== command) return invokeOrchestration(name, args);
    if (++reads === 1) return row;
    if (mode === "waiting") return { ...request, operationId: row.operationId, status: "awaitingGeminiIdle" };
    return { ...request, taskId: "T-141", operationId: row.operationId, status: "geminiResult",
      provider: "google-gemini", model: row.model, accountAlias: row.accountAlias, text: "Complete stream answer",
      review: "a".repeat(63) + "f", revision: mode === "revision" ? "5" : "4", expiresAtMs: Date.now() + 60000 };
  });
  refresh();
  await screen.findByTestId("fleet-model-progress");
  absent("fleet-gemini-answer");
  if (mode === "lock") {
    act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
    absent("fleet-model-review");
    expect(reads).toBe(1);
  } else if (mode === "complete") {
    await waitFor(() => expect(el("fleet-gemini-answer")).toHaveTextContent("Complete stream answer"), { timeout: 3500 });
    absent("fleet-model-progress");
    expect(reads).toBe(2);
  } else if (mode === "waiting") {
    await waitFor(() => expect(el("fleet-model-status")).toHaveTextContent("original session"), { timeout: 3500 });
    absent("fleet-gemini-answer");
  } else {
    await screen.findByTestId("fleet-model-stale", {}, { timeout: 3500 });
    absent("fleet-gemini-answer");
  }
  expect(calls().every(([, args]) => !args.request.answer && !args.request.report)).toBe(true);
});
