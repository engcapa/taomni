import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as files from "../../../lib/ipc/files";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { FleetUsageImport } from "../FleetUsageImport";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const status = "orchestration_usage_import_status";
const verify = "orchestration_usage_import_directory";
const capabilities = ["usage.import.progress", "usage.import.source"];
const owner = { generation: "g", windowLabel: "detached-2" };
const source = "/private/owner/logs";
const review = "d".repeat(64);
const report = { filesScanned: 1, recordsUpserted: 2, cancelled: false, malformedLinesSkipped: 0,
  partialLinesDeferred: 0, symlinksSkipped: 0 };
const job = { phase: "running", ticket: "de4b18b8-1cdf-4f89-b866-d3aa7bb2857b", requestId: "running-1",
  provider: "codex", batches: 1, committedBytes: "1024", updatedAtMs: 12345, report };
const id = (name: string) => screen.queryByTestId("fleet-settings-scan-" + name);
const commands = (cmd: string) => invoke.mock.calls.filter(([endpoint]) => endpoint === cmd);
function reply(cmd: string, args: { requestId?: string }) {
  if (cmd === status) return Promise.resolve({ ...owner, job: null });
  if (cmd === verify) return Promise.resolve({ ...owner, requestId: args.requestId, review });
  return Promise.resolve(null);
}
let hidden = false;
function visible(value: boolean) {
  hidden = !value;
  document.dispatchEvent(new Event("visibilitychange"));
}

beforeEach(() => {
  hidden = false;
  vi.useFakeTimers();
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  invoke.mockReset().mockImplementation(reply);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ ...owner, capabilities, connected: true, subscriptionId: "original" });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

async function ready() {
  await act(async () => { render(<FleetUsageImport />); });
  fireEvent.change(id("dir")!, { target: { value: source } });
  await act(() => vi.advanceTimersByTimeAsync(300));
  expect(id("run")).toBeEnabled();
}

it.each(["empty", "locked", "pending", "hidden", "offline", "unsubscribed", "source", "progress"])(
  "does not pass a private path to an unavailable import owner (%s)", async (reason) => {
    if (reason === "empty" || reason === "locked") vault.setState({ state: reason });
    if (reason === "pending") vault.setState({ transitionPending: true });
    if (reason === "hidden") visible(false);
    if (reason === "offline") fleet.setState({ connected: false });
    if (reason === "unsubscribed") fleet.setState({ subscriptionId: null });
    if (reason === "source" || reason === "progress") {
      fleet.setState({ capabilities: capabilities.filter((c) => !c.endsWith(reason)) });
    }
    await act(async () => { render(<FleetUsageImport />); });
    expect(id("dir")).toBeNull();
    expect(await fleet.getState().scanUsageDirectory(source, "auto", undefined, review)).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  },
);

it.each(["source", "progress", "hidden", "epoch", "empty", "disconnect", "subscription", "window", "generation"])(
  "drops the review even when %s returns before React renders", async (reason) => {
    await ready();
    const button = id("run")!;
    await act(async () => {
      if (reason === "hidden") { visible(false); visible(true); }
      if (reason === "epoch") vault.setState({ securityEpoch: 1 });
      if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
      if (reason === "source" || reason === "progress") {
        fleet.setState({ capabilities: capabilities.filter((c) => !c.endsWith(reason)) });
        fleet.setState({ capabilities });
      }
      if (reason === "disconnect") { fleet.setState({ connected: false }); fleet.setState({ connected: true }); }
      if (reason === "subscription") { fleet.setState({ subscriptionId: null }); fleet.setState({ subscriptionId: "again" }); }
      if (reason === "window") { fleet.setState({ windowLabel: "main" }); fleet.setState(owner); }
      if (reason === "generation") { fleet.setState({ generation: "other" }); fleet.setState(owner); }
      button.click();
    });
    expect(commands("orchestration_request")).toHaveLength(0);
    expect(id("dir")).toHaveValue("");
    expect(id("run")).toBeDisabled();
    expect(commands(status)).toHaveLength(2);
  },
);

it("keeps a reviewed source through routine refreshes in the same authorized window", async () => {
  await ready();
  act(() => fleet.setState({ subscriptionId: "next", capabilities: [...capabilities, "other"].reverse() }));
  expect(id("dir")).toHaveValue(source);
  expect(id("run")).toBeEnabled();
  expect(commands(verify)).toHaveLength(1);
});

it("ignores a native picker and a queued verification after leaving the visible session", async () => {
  await act(async () => { render(<FleetUsageImport />); });
  fireEvent.change(id("dir")!, { target: { value: source } });
  await act(async () => { visible(false); visible(true); await vi.advanceTimersByTimeAsync(300); });
  expect(commands(verify)).toHaveLength(0);
  let finish!: (value: string) => void;
  vi.spyOn(files, "selectOnePath").mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(id("browse")!);
  await act(async () => { visible(false); visible(true); finish(source); });
  await act(() => vi.advanceTimersByTimeAsync(300));
  expect(id("dir")).toHaveValue("");
  expect(commands(verify)).toHaveLength(0);
});

it("requires a fresh review after a delayed directory reply", async () => {
  let finish!: () => void;
  invoke.mockImplementation((cmd, args) => cmd !== verify ? reply(cmd, args) : new Promise((resolve) => {
    finish = () => resolve({ ...owner, requestId: args.requestId, review });
  }));
  await act(async () => { render(<FleetUsageImport />); });
  fireEvent.change(id("dir")!, { target: { value: source } });
  await act(() => vi.advanceTimersByTimeAsync(300));
  await act(async () => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); finish(); });
  expect(id("dir")).toHaveValue("");
  expect(id("run")).toBeDisabled();
});

it("drops delayed status after same-turn permission loss and rechecks before adoption", async () => {
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve({ ...owner, job }); }));
  await act(async () => { render(<FleetUsageImport />); });
  await act(async () => { fleet.setState({ capabilities: [] }); fleet.setState({ capabilities }); finish(); });
  expect(commands(status)).toHaveLength(2);
  expect(fleet.getState().usageScan).toBeNull();
  expect(id("progress")).toBeNull();
});

it("cannot resume or fall back to an unchecked legacy path after losing directory verification", async () => {
  fleet.setState({ capabilities: [] });
  expect(await fleet.getState().scanUsageDirectory(source)).toBeNull();
  fleet.setState({ connected: false, subscriptionId: null });
  fleet.setState({ connected: true, subscriptionId: "renewed" });
  expect(await fleet.getState().scanUsageDirectory(source)).toBeNull();
  expect(commands("orchestration_request")).toHaveLength(0);
});

it("discards the path with Settings closed and recovers only the fresh status on return", async () => {
  let finish!: () => void;
  invoke.mockImplementationOnce((_cmd, { request }) => new Promise((resolve) => {
    finish = () => resolve({ ok: true, requestId: request.requestId, result: report });
  }));
  const scan = fleet.getState().scanUsageDirectory(source, "auto", undefined, review);
  const requestId = fleet.getState().usageScan!.requestId;
  visible(false);
  expect(fleet.getState().usageScan).toBeNull();
  expect(await fleet.getState().cancelUsageScan()).toBe(false);
  visible(true);
  invoke.mockResolvedValueOnce({ ...owner, job: { ...job, requestId } });
  await act(async () => { render(<FleetUsageImport />); });
  expect(id("dir")).toHaveValue("");
  expect(id("cancel")).toBeEnabled();
  await act(async () => { finish(); expect(await scan).toBeNull(); });
  expect(fleet.getState().usageScan).toMatchObject({ requestId, directory: "", phase: "running" });
  expect(commands("orchestration_request")).toHaveLength(1);
});

it("forgets a pending cancellation and never applies its receipt to a re-adopted job", async () => {
  invoke.mockResolvedValueOnce({ ...owner, job });
  await act(async () => { render(<FleetUsageImport />); });
  let finish!: () => void;
  invoke.mockImplementationOnce((_cmd, { request }) => new Promise((resolve) => {
    finish = () => resolve({ ok: true, requestId: request.requestId, result: { cancelRequested: true } });
  }));
  await act(async () => {
    const cancel = fleet.getState().cancelUsageScan();
    fleet.setState({ connected: false });
    expect(fleet.getState().usageScan).toBeNull();
    fleet.setState({ connected: true });
    invoke.mockResolvedValueOnce({ ...owner, job });
    finish();
    expect(await cancel).toBe(false);
  });
  expect(fleet.getState().usageScan).toMatchObject({ requestId: job.requestId, directory: "", phase: "running" });
  expect(id("cancel")).toBeEnabled();
});

it("forgets a rejected directory after the owner clears it and keeps the failure on reopen", async () => {
  invoke.mockImplementation((cmd, args) => cmd !== "orchestration_request" ? reply(cmd, args)
    : Promise.resolve({ ok: false, requestId: args.request.requestId, error: { messageKey: "orch.error.scanSourceChanged" } }));
  await ready();
  await act(async () => { id("run")!.click(); });
  expect(fleet.getState().usageScan).toMatchObject({ phase: "failed", directory: source });
  fireEvent.change(id("dir")!, { target: { value: "" } });
  cleanup();
  await act(async () => { render(<FleetUsageImport />); });
  expect(id("dir")).toHaveValue("");
  expect(id("run")).toBeDisabled();
  expect(fleet.getState().usageScan).toMatchObject({ phase: "failed", directory: "", sourceChanged: true });
  expect(commands("orchestration_request")).toHaveLength(1);
});
