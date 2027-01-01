import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  allowedQuery, historyBinding, validHistoryReply,
  type HistoryCommand, type HistoryIndex, type HistorySnapshot,
} from "../../../lib/orchestration/historySearch";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_history_search";
const id = (name: string) => screen.getByTestId("fleet-index-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const commands = (): HistoryCommand[] => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, arg]) => arg.request.command);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const cancel = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
const ready = async () => waitFor(() => expect(id("open")).toBeEnabled());

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=history-index");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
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
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  expect(commands()).toEqual([]);
  click("open");
  await screen.findByTestId("fleet-index-source");
}

async function build(source: string) {
  change("source", source);
  click("build");
  await confirm();
  await waitFor(() => expect(id("status")).toHaveTextContent("Ready"));
}

it("requires source-specific consent and searches only selected bindings on deliberate keyboard submission", async () => {
  await open();
  id("build").focus();
  click("build");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("run-billing-1");
  await cancel();
  await ready();
  expect(commands()).toEqual([{ type: "status" }]);
  expect(id("build")).toHaveFocus();
  await build("objective");
  await build("tasks");
  expect(id("select-tasks")).not.toBeChecked();
  change("query", "payment");
  expect(id("submit")).toBeDisabled();
  click("select-tasks");
  id("query").focus();
  fireEvent.keyDown(id("query"), { key: "Enter", keyCode: 229 });
  fireEvent.keyDown(id("query"), { key: "Escape", isComposing: true });
  fireEvent.compositionStart(id("query"));
  for (const key of ["Enter", "Escape"]) {
    expect(fireEvent.keyDown(id("query"), { key })).toBe(true);
    expect(id("query")).toHaveValue("payment");
  }
  fireEvent.compositionEnd(id("query"));
  fireEvent.keyDown(id("query"), { key: "Escape", keyCode: 229 });
  expect(id("query")).toHaveValue("payment");
  expect(id("query")).toHaveValue("payment");
  expect(commands()).toHaveLength(3);
  fireEvent.keyDown(id("query"), { key: "Enter" });
  expect(await screen.findByTestId("fleet-index-results")).toHaveTextContent("T-141");
  expect(id("results")).not.toHaveTextContent("run-billing-1");
  expect(id("results")).not.toHaveTextContent("ledger write");
  expect(commands().at(-1)).toMatchObject({ type: "query", query: "payment", indexes: [{ source: "tasks", revision: 2 }] });
  click("select-objective");
  expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  click("submit");
  expect(await screen.findByTestId("fleet-index-results")).toHaveTextContent("run-billing-1");
  expect(id("results")).toHaveTextContent("T-141");
  change("query", "other");
  click("submit");
  expect(await screen.findByTestId("fleet-index-results")).toHaveTextContent("No matching records");
  fireEvent.keyDown(id("query"), { key: "Escape" });
  expect(id("query")).toHaveValue("");
  expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  fireEvent.keyDown(id("query"), { key: "Escape" });
  expect(screen.queryByTestId("fleet-tools-modal")).toBeNull();
});

// Deliver the whole change before React can render the intermediate snapshot.
function interruptOwner(kind: string) {
  const before = fleet.getState();
  const security = vault.getState();
  act(() => {
    switch (kind) {
      case "subscription": fleet.setState({ subscriptionId: "temporary" }); break;
      case "permission": fleet.setState({ capabilities: before.capabilities.filter((c) => c !== "run.tools") }); break;
      case "task": fleet.setState({ selectedTaskId: null }); break;
      case "duplicate": fleet.setState({ tasks: [...before.tasks, ...before.tasks] }); break;
      case "run": fleet.setState({ runs: [...before.runs, ...before.runs] }); break;
      case "replacement": fleet.setState({ runs: before.runs.map((row) => ({ ...row, createdAtMs: row.createdAtMs + 1 })) }); break;
      case "project": fleet.setState({ runs: before.runs.map((row) => ({ ...row, projectId: "temporary" })) }); break;
      case "frozen": fleet.setState({ runs: before.runs.map((row) => ({ ...row, state: "frozen" })) }); break;
      case "attempt": fleet.setState({ tasks: before.tasks.map((row) => ({ ...row, attemptCount: row.attemptCount + 1 })) }); break;
      case "window": fleet.setState({ windowLabel: "elsewhere" }); break;
      case "new run": fleet.setState({ newRunOpen: true }); break;
      case "page": fleet.setState({ page: "usage" }); break;
      case "offline": fleet.setState({ connected: false }); break;
      case "rotation": vault.setState({ securityEpoch: security.securityEpoch + 1 }); break;
      case "locking": vault.setState({ transitionPending: true }); break;
      case "hidden": {
        const visibility = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
        document.dispatchEvent(new Event("visibilitychange"));
        visibility.mockRestore();
        document.dispatchEvent(new Event("visibilitychange"));
        break;
      }
      default: throw new Error("Unknown interruption");
    }
    vault.setState(security, true);
    fleet.setState(before, true);
  });
}

it.each(["subscription", "permission", "task", "duplicate", "run", "replacement", "project", "frozen", "attempt",
  "window", "new run", "page", "offline", "rotation", "locking", "hidden"])(
  "withdraws pending index creation after a transient change to %s", async (kind) => {
    await open();
    click("build");
    await screen.findByTestId("confirm-dialog-confirm");
    interruptOwner(kind);
    expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
    expect(screen.queryByTestId("fleet-index-source")).toBeNull();
    expect(commands()).toEqual([{ type: "status" }]);
    click("open");
    await screen.findByTestId("fleet-index-source");
    expect(commands()).toEqual([{ type: "status" }, { type: "status" }]);
  },
);

it("clears both selected sources, text and results before another owner can delete the index", async () => {
  await open();
  await build("objective");
  await build("tasks");
  click("select-objective");
  click("select-tasks");
  change("query", "payment");
  click("submit");
  expect(await screen.findByTestId("fleet-index-results")).toHaveTextContent("T-141");
  const { runs, tasks } = fleet.getState();
  act(() => fleet.setState({ runs: runs.map((row) => ({ ...row })), tasks: tasks.map((row) => ({ ...row })) }));
  expect(id("results")).toHaveTextContent("run-billing-1");
  interruptOwner("subscription");
  expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  expect(screen.queryByTestId("fleet-index-query")).toBeNull();
  click("open");
  expect(await screen.findByTestId("fleet-index-query")).toHaveValue("");
  expect(id("select-tasks")).not.toBeChecked();
  expect(id("select-objective")).not.toBeChecked();
  click("forget");
  await screen.findByTestId("confirm-dialog-confirm");
  interruptOwner("locking");
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(commands().map((cmd) => cmd.type)).toEqual(["status", "start", "start", "query", "status"]);
});

it("does not resume a claimed page after a transient owner change or overwrite fresh status", async () => {
  await open();
  const release = holdNextPage();
  change("source", "events");
  click("build");
  await confirm();
  await waitFor(() => expect(id("status")).toHaveTextContent("32 indexed"));
  interruptOwner("permission");
  expect(screen.queryByTestId("fleet-index-source")).toBeNull();
  click("open");
  await screen.findByTestId("fleet-index-source");
  change("source", "events");
  expect(id("status")).toHaveTextContent("32 indexed");
  await act(async () => release());
  expect(commands().filter((cmd) => cmd.type === "continue")).toHaveLength(1);
  expect(id("status")).toHaveTextContent("32 indexed");
});

it("allows a fresh read after settlement but never presents frozen or archived history", async () => {
  await open();
  const update = (state: "settled" | "frozen" | "archived") => act(() => fleet.setState((s) => ({
    runs: s.runs.map((row) => row.id === "run-billing-1" ? { ...row, state } : row),
  })));
  update("settled");
  expect(screen.queryByTestId("fleet-index-source")).toBeNull();
  click("open");
  await screen.findByTestId("fleet-index-source");
  update("frozen");
  expect(screen.queryByTestId("fleet-index-open")).toBeNull();
  update("archived");
  expect(screen.queryByTestId("fleet-index-open")).toBeNull();
  update("settled");
  expect(screen.queryByTestId("fleet-tools-modal")).toBeNull();
  expect(screen.queryByTestId("fleet-index-open")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-run-tools"));
  expect(id("open")).toBeEnabled();
  expect(screen.queryByTestId("fleet-index-source")).toBeNull();
  expect(commands()).toEqual([{ type: "status" }, { type: "status" }]);
});

function holdNextPage() {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint && args.request.command.type === "continue") await gate;
    return invokeOrchestration(cmd, args);
  });
  return release;
}

it("pauses after the claimed page, resumes after reopening and forgets only the reviewed source", async () => {
  await open();
  await build("tasks");
  const release = holdNextPage();
  change("source", "events");
  click("build");
  await confirm();
  await waitFor(() => expect(id("status")).toHaveTextContent("32 indexed"));
  expect(id("build")).toHaveAttribute("aria-busy", "true");
  expect(id("source")).toBeDisabled();
  click("pause");
  expect(id("pause")).toBeDisabled();
  await act(async () => release());
  await ready();
  expect(id("status")).toHaveTextContent("Paused · 64 indexed");
  expect(screen.queryByTestId("fleet-index-select-events")).toBeNull();
  expect(commands().filter(({ type }) => type === "continue")).toHaveLength(1);
  fireEvent.click(screen.getByTestId("fleet-tools-close"));
  fireEvent.click(screen.getByTestId("fleet-run-tools"));
  click("open");
  await screen.findByTestId("fleet-index-source");
  change("source", "events");
  click("resume");
  await ready();
  expect(id("status")).toHaveTextContent("65 indexed");
  expect(commands().at(-1)).toMatchObject({ type: "continue", current: { source: "events", revision: 3 } });
  click("select-events");
  change("query", "task");
  click("submit");
  expect(await screen.findByTestId("fleet-index-results")).toHaveTextContent("Showing the first 20");
  expect(id("results").querySelectorAll("li")).toHaveLength(20);
  click("forget");
  await cancel();
  await ready();
  expect(id("select-events")).toBeChecked();
  click("forget");
  await confirm();
  await ready();
  expect(id("status")).toHaveTextContent("No index yet");
  expect(screen.queryByTestId("fleet-index-select-events")).toBeNull();
  expect(id("select-tasks")).toBeEnabled();
  expect(commands().at(-1)).toMatchObject({ type: "forget", current: { source: "events", revision: 4 }, confirmed: true });
});

it("discards a late page after Vault relock and does not schedule another", async () => {
  await open();
  const release = holdNextPage();
  change("source", "events");
  click("build");
  await confirm();
  await waitFor(() => expect(id("status")).toHaveTextContent("32 indexed"));
  act(() => vault.setState({ state: "locked", securityEpoch: 12 }));
  expect(screen.queryByTestId("fleet-index-open")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 13 }));
  await act(async () => release());
  expect(screen.queryByTestId("fleet-index-status")).toBeNull();
  expect(commands().filter(({ type }) => type === "continue")).toHaveLength(1);
});

it("withdraws the original approval when the generation changes, also in Chinese", async () => {
  setLocale("zh-CN");
  await open();
  expect(id("status")).toHaveTextContent("尚未建立索引");
  change("source", "sessions");
  click("build");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("会话的服务商和版本");
  act(() => fleet.setState({ generation: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(commands()).toEqual([{ type: "status" }]);
});

it("requires fresh status and a new opt-in when the underlying source changes", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=history-index&historyChanges=1");
  await open();
  await build("objective");
  click("select-objective");
  change("query", "payment");
  click("submit");
  expect(await screen.findByTestId("fleet-index-error")).toHaveTextContent("source or index changed");
  expect(screen.queryByTestId("fleet-index-select-objective")).toBeNull();
  click("open");
  expect(await screen.findByTestId("fleet-index-status")).toHaveTextContent("Rebuild");
  await build("objective");
  expect(commands().at(-1)).toMatchObject({ type: "start", previous: { source: "objective", revision: 3 } });
  expect(id("select-objective")).not.toBeChecked();
  expect(id("query")).toHaveValue("");
});

it("R2226 discards every result on a same-revision count change and requires fresh status and selection", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=history-index&historyCounts=1");
  await open();
  await build("objective");
  await build("tasks");
  click("select-objective");
  click("select-tasks");
  change("query", "payment");
  await act(async () => { click("submit"); });
  expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  expect(id("error")).toHaveTextContent("source or index changed");
  expect(screen.queryByTestId("fleet-index-query")).toBeNull();
  expect(commands().filter((entry) => entry.type === "query")).toHaveLength(1);
  await act(async () => { click("open"); });
  expect(id("query")).toHaveValue("");
  expect(id("select-tasks")).not.toBeChecked();
  expect(id("select-objective")).not.toBeChecked();
  change("query", "payment");
  expect(id("submit")).toBeDisabled();
  click("select-objective");
  click("select-tasks");
  await act(async () => { click("submit"); });
  expect(id("results")).toHaveTextContent("run-billing-1");
  expect(id("results")).toHaveTextContent("T-141");
  const last = commands().at(-1)!;
  expect(last.type).toBe("query");
  if (last.type === "query") {
    expect(last.indexes).toHaveLength(2);
    for (const binding of last.indexes) expect(Object.keys(binding).sort()).toEqual(["indexRef", "revision", "source"]);
  }
});

it("R2226 checks all query tokens before keyboard or button submission, including the 32-token boundary", async () => {
  await open();
  await build("objective");
  click("select-objective");
  for (const value of ["汉".repeat(33), "a.".repeat(33), "汉".repeat(31) + " A.B"]) {
    change("query", value);
    await act(async () => { fireEvent.keyDown(id("query"), { key: "Enter" }); });
    expect(commands().filter((entry) => entry.type === "query")).toHaveLength(0);
    expect(id("submit")).toBeDisabled();
    expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  }
  const text = "汉".repeat(30) + " 韩文";
  change("query", text);
  expect(id("submit")).toBeEnabled();
  await act(async () => { fireEvent.keyDown(id("query"), { key: "Enter" }); });
  expect(commands().at(-1)).toMatchObject({ type: "query", query: text });
  expect(id("results")).toHaveTextContent("No matching records");
});

it("R2226 keeps Enter blocked after a private query rejection until the user edits it", async () => {
  await open();
  await build("objective");
  click("select-objective");
  change("query", "original terms");
  invoke.mockRejectedValueOnce("orch.error.invalidQuery");
  await act(async () => { click("submit"); });
  expect(id("query")).toHaveAttribute("aria-invalid", "true");
  expect(id("submit")).toBeDisabled();
  await act(async () => { fireEvent.keyDown(id("query"), { key: "Enter" }); });
  expect(commands().filter((entry) => entry.type === "query")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-index-results")).toBeNull();
  change("query", "payment");
  await act(async () => { fireEvent.keyDown(id("query"), { key: "Enter" }); });
  expect(id("results")).toHaveTextContent("run-billing-1");
});

const currentEvents: HistoryIndex = {
  source: "events", indexRef: "abbcccdd-e123-4234-83cd-123456789abc", revision: 3,
  state: "ready", indexed: 40, excluded: 3,
};

it.each([
  ["same total", { indexed: 39, excluded: 4 }],
  ["new status", { state: "limited" }],
  ["different source", { source: "sessions" }],
  ["old page", { revision: 2, indexed: 30, excluded: 2 }],
  ["new ready page", { revision: 4, indexed: 65 }],
  ["stale with more records", { revision: 4, state: "stale", indexed: 41 }],
] as const)("R2226 rejects a refresh that reuses an index with %s", async (_, patch) => {
  await open();
  let row = currentEvents;
  invoke.mockImplementation(async (cmd, args) => cmd !== endpoint ? invokeOrchestration(cmd, args)
    : { runId: args.request.runId, generation: args.request.generation, indexes: [{ ...row }], results: null });
  await act(async () => { click("open"); });
  click("select-events");
  change("query", "payment");
  row = { ...currentEvents, ...patch };
  await act(async () => { click("open"); });
  expect(screen.queryByTestId("fleet-index-source")).toBeNull();
  expect(id("error")).toHaveTextContent("source or index changed");
  expect(commands().every((entry) => entry.type === "status")).toBe(true);
  row = currentEvents;
  await act(async () => { click("open"); });
  expect(id("query")).toHaveValue("");
  expect(id("select-events")).not.toBeChecked();
});

it("R2226 accepts skipped progress snapshots, stale invalidation and a genuinely rebuilt source", async () => {
  await open();
  let row: HistoryIndex = { ...currentEvents, revision: 2, indexed: 31, excluded: 1, state: "partial" };
  invoke.mockImplementation(async (cmd, args) => cmd !== endpoint ? invokeOrchestration(cmd, args)
    : { runId: args.request.runId, generation: args.request.generation, indexes: [{ ...row }], results: null });
  await act(async () => { click("open"); });
  change("source", "events");
  expect(id("status")).toHaveTextContent("31 indexed");
  row = { ...currentEvents, revision: 4, indexed: 66, excluded: 3 };
  await act(async () => { click("open"); });
  click("select-events");
  await act(async () => { click("open"); });
  expect(id("select-events")).toBeChecked();
  row = { ...row, revision: 5, state: "stale" };
  await act(async () => { click("open"); });
  expect(id("status")).toHaveTextContent("Rebuild");
  expect(screen.queryByTestId("fleet-index-select-events")).toBeNull();
  row = { ...currentEvents, indexRef: crypto.randomUUID() };
  await act(async () => { click("open"); });
  expect(id("select-events")).not.toBeChecked();
  expect(screen.queryByTestId("fleet-index-error")).toBeNull();
});

it("rejects wrong owners, mixed sets, regressing counters, duplicate results and unexpected data", () => {
  const context = { generation: "current", runId: "run" };
  const index: HistoryIndex = {
    indexRef: "abbcccdd-e123-4234-83cd-123456789abc", source: "tasks", revision: 3,
    state: "ready", indexed: 40, excluded: 3,
  };
  const binding = historyBinding(index);
  const row = { ...binding, entities: ["id"], more: false };
  const snapshot: HistorySnapshot = { ...context, indexes: [index], results: [row] };
  const command: HistoryCommand = { type: "query", indexes: [binding], query: "name" };
  const valid = (patch: Partial<HistorySnapshot>) => validHistoryReply({ ...snapshot, ...patch }, context, command);
  expect(valid({})).toBe(true);
  for (const patch of [
    { generation: "other" }, { runId: "other" }, { indexes: [index, index] }, { results: null }, { results: [] },
    { indexes: [{ ...index, indexed: 80 }] }, { results: [{ ...row, entities: ["id", "id"] }] },
    { results: [{ ...row, more: true }] }, { results: [{ ...row, snippet: "must not leak" }] },
    { results: [{ ...row, entities: ["../name"] }] }, { results: [{ ...row, revision: 5 }] },
    { results: [{ ...row, indexRef: "different" }] }, { indexes: [{ ...index, revision: 2 }] },
  ]) expect(valid(patch)).toBe(false);
  const before: HistoryIndex = { ...index, state: "partial", revision: 2, indexed: 28, excluded: 4 };
  const next: HistoryCommand = { type: "continue", current: historyBinding(before) };
  const receipt = { ...snapshot, results: null };
  expect(validHistoryReply(receipt, context, next, before)).toBe(false);
  expect(validHistoryReply({ ...receipt, indexes: [{ ...index, excluded: 4 }] }, context, next, before)).toBe(true);
  expect(validHistoryReply(receipt, context, { type: "forget", confirmed: true, current: binding }, index)).toBe(false);
  expect(validHistoryReply(receipt, context, { type: "start", confirmed: true, source: "tasks", previous: binding }, index)).toBe(false);
  for (const bad of ["\t", "a\n", "...", "a ".repeat(9), "中".repeat(86)]) expect(allowedQuery(bad)).toBe(false);
  expect(allowedQuery("主机 状态")).toBe(true);
});
