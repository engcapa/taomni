import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { streamUpdate, validReport, type ModelReport, type ModelTicket } from "../../../lib/orchestration/modelReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { streamFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_model_review";
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const target = { ...request, taskId: "T-141", agentId: "Claude Code" };
const calls = () => invoke.mock.calls.filter(([name]) => name === command);
const id = (name: string) => screen.getByTestId("fleet-model-" + name);
const ticket = () => streamFixture({ request }, request.generation, {}) as ModelTicket & { status: "sending" };

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=model-stream");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-model-read"));
  await screen.findByTestId("fleet-model-progress");
}

it("shows provisional bytes, rejects a regression, and permits a fresh read without exposing the body", async () => {
  await open();
  expect(id("progress")).toHaveTextContent("32768 response bytes checked");
  expect(screen.queryByTestId("fleet-model-body")).toBeNull();
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
  await screen.findByTestId("fleet-model-stale", {}, { timeout: 3000 });
  expect(id("status")).toHaveTextContent("Waiting for delivery");
  expect(id("progress")).toHaveTextContent("32768 response bytes checked");
  fireEvent.click(id("read"));
  await screen.findByTestId("fleet-model-progress");
  expect(screen.queryByTestId("fleet-model-stale")).toBeNull();
  expect(calls().map(([, args]) => args)).toEqual([{ request }, { request }, { request }]);
  act(() => setLocale("zh-CN"));
  expect(id("progress")).toHaveTextContent("正在等待完整终态");
});

it("accepts progress and the matching terminal operation once without another model send", async () => {
  let delivered = 0;
  const first = ticket();
  invoke.mockImplementation(async (name, args) => {
    if (name !== command) return invokeOrchestration(name, args);
    delivered += 1;
    if (delivered === 3) return { ...request, status: "confirmed", operationId: first.operationId };
    return { ...first, verifiedBytes: 1024 * delivered };
  });
  await open();
  expect(id("progress")).toHaveTextContent("1024 response bytes checked");
  await waitFor(() => expect(id("progress")).toHaveTextContent("2048 response bytes checked"), { timeout: 3000 });
  await waitFor(() => expect(id("status")).toHaveTextContent("A complete model response was received"), { timeout: 3000 });
  expect(screen.queryByTestId("fleet-model-progress")).toBeNull();
  expect(screen.queryByTestId("fleet-model-cancel")).toBeNull();
  expect(calls().every(([, args]) => args.request.answer === undefined)).toBe(true);
});

it("discards a late receipt after the owner locks the Vault", async () => {
  let reply!: (value: unknown) => void;
  invoke.mockImplementation(async (name, args) => {
    if (name !== command) return invokeOrchestration(name, args);
    if (calls().length === 1) return ticket();
    return new Promise((resolve) => { reply = resolve; });
  });
  await open();
  await waitFor(() => expect(reply).toBeTypeOf("function"), { timeout: 3000 });
  act(() => vault.setState({ securityEpoch: 1, requiresUnlock: true, state: "locked" }));
  await act(async () => reply({ ...request, status: "confirmed", operationId: ticket().operationId }));
  expect(screen.queryByTestId("fleet-model-review")).toBeNull();
  expect(calls()).toHaveLength(2);
});

it("checks byte range, owner, endpoint, review and status transitions", () => {
  const prior = ticket();
  expect(validReport(prior, target)).toBe(true);
  for (const patch of [
    { requestId: "", verifiedBytes: -1 }, { verifiedBytes: 1.5 }, { verifiedBytes: 8388609 },
    { verifiedBytes: 1 }, { generation: "other" }, { accountAlias: "f".repeat(16) },
    { operationId: crypto.randomUUID() }, { availabilityCheck: true }, { verifiedBytes: undefined },
    { key: "no" }, { responseStream: false }, { body: "secret" }, { review: "0".repeat(64) },
  ]) expect(streamUpdate(prior, { ...prior, ...patch } as ModelReport, target)).toBe(false);
  const final = { ...request, status: "unknown" as const, operationId: prior.operationId };
  expect(streamUpdate(prior, final, target)).toBe(true);
  expect(streamUpdate(prior, { ...final, operationId: crypto.randomUUID() }, target)).toBe(false);
});
