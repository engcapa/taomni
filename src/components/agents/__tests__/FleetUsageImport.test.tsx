import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as files from "../../../lib/ipc/files";
import { getLocale, setLocale } from "../../../lib/i18n";
import { importStatus, validProgress, type ImportProgress } from "../../../lib/orchestration/usageImport";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetUsageImport } from "../FleetUsageImport";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-settings-scan-" + key);
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_usage_import_status";
const commands = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "usage.scan" ? [args.request] : []);
const report = {
  filesScanned: 1, recordsUpserted: 64, malformedLinesSkipped: 0, partialLinesDeferred: 1,
  symlinksSkipped: 1, cancelled: false,
};
const job: ImportProgress = {
  ticket: "0121d710-a220-42df-b3e4-28c48416d972", requestId: "scan-last", provider: "codex", phase: "interrupted",
  batches: 1, committedBytes: "9223372036854775808", report, updatedAtMs: Date.now(),
};
const snapshot = { generation: "g", windowLabel: "main", job };
const fill = () => fireEvent.change(id("dir"), { target: { value: "/logs/example" } });

beforeEach(() => {
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ connected: true, generation: "g", capabilities: ["usage.import.progress"], windowLabel: "main" });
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

it("requires a verified status and the same source and preserves a refused continuation on reopen", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-import&statusFailure=1");
  fleet.setState(fleet.getInitialState(), true);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-settings-scan-unverified");
  fill();
  expect(id("run")).toBeDisabled();
  fireEvent.change(id("dir"), { target: { value: "" } });
  fireEvent.click(id("refresh"));
  await screen.findByTestId("fleet-settings-scan-resume");
  expect(id("resume")).toBeDisabled();
  expect(id("progress")).toHaveTextContent("8192 bytes");
  expect(id("progress")).toHaveTextContent("64 usage records");
  expect(id("progress")).toHaveTextContent("Links skipped 1");
  expect(commands()).toHaveLength(0);
  fill();
  await waitFor(() => expect(id("resume")).toBeEnabled());
  fireEvent.click(id("resume"));
  expect(await screen.findByTestId("fleet-settings-scan-status")).toHaveTextContent("select the original directory");
  expect(commands().map((r) => r.params)).toEqual([{
    directory: "/logs/example", provider: "auto", resumeTicket: job.ticket, directoryReview: "a".repeat(64),
  }]);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await waitFor(() => expect(screen.queryByTestId("fleet-settings-modal")).toBeNull());
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-settings-scan-resume");
  expect(id("status")).toHaveTextContent("select the original directory");
  expect(id("progress")).toHaveTextContent("8192 bytes");
  expect(commands()).toHaveLength(1);
  expect(fleet.getState().error).toBeNull();
});

it("adopts a running scan, waits for cancellation confirmation and never restores its directory", async () => {
  vi.useFakeTimers();
  let phase = "running";
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint) return { ...snapshot, job: { ...job, phase,
      report: { ...report, cancelled: phase === "cancelled" } } };
    expect(args.request.command).toBe("usage.scan_cancel");
    expect(args.request.params).toEqual({ scanRequestId: "scan-last" });
    phase = "cancelling";
    return { ok: true, requestId: args.request.requestId, result: { cancelRequested: true } };
  });
  await act(async () => { render(<FleetUsageImport />); });
  expect(id("dir")).toHaveValue("");
  expect(id("dir")).toHaveAttribute("readonly");
  expect(id("progress")).toHaveTextContent("9223372036854775808");
  await act(async () => { fireEvent.click(id("cancel")); });
  expect(id("cancel")).toBeDisabled();
  expect(screen.queryByTestId("fleet-settings-scan-status")).toBeNull();
  phase = "cancelled";
  await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
  expect(id("status")).toHaveTextContent("Scan cancelled after 1 files (64 records imported)");
  expect(id("resume")).toBeDisabled();
  expect(commands()).toHaveLength(0);
});

it("does not let a slow status overwrite the request, a stale completion or a locked Vault", async () => {
  let finish!: (value: unknown) => void;
  let stale!: (value: unknown) => void;
  invoke.mockImplementation(async (cmd) => {
    if (cmd !== endpoint) return new Promise((resolve) => { finish = resolve; });
    if (!commands().length) return snapshot;
    return new Promise((resolve) => { stale = resolve; });
  });
  const view = render(<FleetUsageImport />);
  await screen.findByTestId("fleet-settings-scan-resume");
  fill();
  fireEvent.click(id("resume"));
  const [{ requestId, params }] = commands();
  expect(params).toEqual({ provider: "codex", directory: "/logs/example", resumeTicket: job.ticket });
  await waitFor(() => expect(stale).toBeTypeOf("function"));
  await act(async () => stale(snapshot));
  expect(id("cancel")).toBeEnabled();
  expect(screen.queryByTestId("fleet-settings-scan-progress")).toBeNull();
  view.unmount();
  act(() => vault.setState({ securityEpoch: 1, state: "locked", requiresUnlock: true }));
  expect(fleet.getState().usageScan).toBeNull();
  await act(async () => finish({ ok: true, requestId, result: report }));
  expect(fleet.getState().usageScan).toBeNull();
  render(<FleetUsageImport />);
  expect(screen.queryByTestId("fleet-settings-scan-dir")).toBeNull();
  act(() => vault.setState({ securityEpoch: 2, state: "unlocked", requiresUnlock: false }));
  expect(id("dir")).toHaveValue("");
  expect(commands()).toHaveLength(1);
});

it("preserves a late terminal receipt while a cancellation acknowledgement is still pending", async () => {
  let finish!: (value: unknown) => void;
  let cancel!: (value: unknown) => void;
  let cancelId = "";
  invoke.mockImplementation(async (_, args) => {
    const { request } = args;
    if (request.command === "usage.scan") return new Promise((resolve) => { finish = resolve; });
    if (request.command === "usage.scan_cancel") {
      cancelId = request.requestId;
      return new Promise((resolve) => { cancel = resolve; });
    }
    return { ok: false };
  });
  const scan = fleet.getState().scanUsageDirectory("/logs");
  const ask = fleet.getState().cancelUsageScan();
  finish({ requestId: commands()[0].requestId, ok: true, result: report });
  expect(await scan).toEqual(report);
  cancel({ ok: true, requestId: cancelId, result: { cancelRequested: true } });
  expect(await ask).toBe(false);
  expect(fleet.getState().usageScan?.phase).toBe("completed");
});

it("rejects foreign, unbounded, contradictory or content-bearing status and scan responses", async () => {
  for (const candidate of [
    { ...job, report: { ...report, path: "no" } }, { ...job, batches: 0 },
    { ...job, phase: "cancelled" }, { ...job, requestId: "bad\n" },
    { ...job, committedBytes: "18446744073709551616" }, { ...job, committedBytes: "01" },
    { ...job, ticket: "" }, { ...job, report: { ...report, recordsUpserted: -1 } },
  ]) expect(validProgress(candidate as ImportProgress)).toBe(false);
  for (const invalid of [{ ...snapshot, windowLabel: "other" }, { ...snapshot, content: "x" }, null]) {
    invoke.mockResolvedValueOnce(invalid);
    await expect(importStatus("g", "main")).rejects.toThrow();
  }
  setLocale("zh-CN");
  invoke.mockImplementation(async (cmd, args) => cmd === endpoint ? snapshot : {
    requestId: args.request.requestId, ok: true, result: { filesScanned: 1, recordsUpserted: 1, cancelled: false },
  });
  render(<FleetUsageImport />);
  await screen.findByTestId("fleet-settings-scan-resume");
  expect(id("resume")).toHaveTextContent("继续上次导入");
  fill();
  fireEvent.click(id("run"));
  expect(await screen.findByTestId("fleet-settings-scan-status")).toHaveTextContent("扫描失败");
  invoke.mockResolvedValueOnce({ requestId: "another", ok: true, result: report });
  await act(async () => { expect(await fleet.getState().scanUsageDirectory("/logs")).toBeNull(); });
  expect(id("status")).toHaveTextContent("扫描失败");
});

it("checks the exact dropped or selected directory and ignores obsolete results and composing Enter", async () => {
  vi.useFakeTimers();
  fleet.setState({ capabilities: ["usage.import.progress", "usage.import.source"] });
  const browse = vi.spyOn(files, "selectOnePath").mockResolvedValueOnce(null).mockResolvedValueOnce("/logs/example");
  let old!: (value: unknown) => void;
  let before!: string;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint) return snapshot;
    if (cmd === "orchestration_usage_import_directory") {
      if (args.directory === "/old") {
        before = args.requestId;
        return new Promise((resolve) => { old = resolve; });
      }
      if (args.directory !== "/logs/example") return { ...snapshot, requestId: args.requestId };
      return { generation: "g", windowLabel: "main", requestId: args.requestId, review: "c".repeat(64) };
    }
    return { ok: false, requestId: args.request.requestId };
  });
  await act(async () => { render(<FleetUsageImport />); });
  fireEvent.drop(id("dir"), { dataTransfer: { files: [], getData: () => "file:///old" } });
  expect(id("dir")).toHaveValue("/old");
  await act(async () => { await vi.advanceTimersByTimeAsync(260); });
  fireEvent.change(id("dir"), { target: { value: "/obsolete" } });
  await act(async () => { await vi.advanceTimersByTimeAsync(260); });
  expect(id("dir")).toHaveAttribute("aria-invalid", "true");
  await act(async () => old({ generation: "g", windowLabel: "main", requestId: before, review: "b".repeat(64) }));
  expect(id("resume")).toBeDisabled();
  await act(async () => { fireEvent.click(id("browse")); });
  expect(id("dir")).toHaveValue("/obsolete");
  await act(async () => { fireEvent.click(id("browse")); });
  expect(browse).toHaveBeenCalledTimes(2);
  expect(id("dir")).toHaveFocus();
  expect(id("dir")).toHaveValue("/logs/example");
  expect(id("resume")).toBeDisabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(260); });
  expect(id("resume")).toBeEnabled();
  fireEvent.keyDown(id("dir"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("dir"), { key: "Enter", keyCode: 229 });
  expect(commands()).toHaveLength(0);
  await act(async () => { fireEvent.keyDown(id("dir"), { key: "Enter" }); });
  expect(commands().map((r) => r.params)).toEqual([{
    directory: "/logs/example", directoryReview: "c".repeat(64), provider: "codex", resumeTicket: job.ticket,
  }]);
});
