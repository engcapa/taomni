import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { HistorySnapshot } from "../../../lib/orchestration/historySearch";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const href = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_history_search";
const peer = "10000000000040008000000000000002";
const timeout = { timeout: 9000 };
const get = (key: string) => screen.getByTestId("fleet-" + key);
const find = (key: string) => screen.findByTestId("fleet-" + key, {}, timeout);
const absent = (key: string) => expect(screen.queryByTestId("fleet-" + key)).toBeNull();
const click = (key: string) => fireEvent.click(get(key));
const change = (key: string, value: string) => fireEvent.change(get(key), { target: { value } });
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm", {}, timeout));
const commands = () => invoke.mock.calls.filter(([name]) => name === endpoint).map(([, args]) => args.request.command);
const actions = () => commands().map((command) => command.action?.type ?? command.type);
const crossTable = [
  ["compare", "history", "compare-2-1", "task-" + peer, "Verify payment report", "check"],
  ["sources", "sources", "sources-2-1", "task-" + peer, "Verify payment report", "checkSources"],
] as const;
const modeTable = [
  ["index", "index", "index-1-1", "T-142", "Confirm retry window duration", "status"],
  ...crossTable,
] as const;
type Mode = typeof modeTable[number][0];
const single = "history-task-index-1-1";

beforeEach(() => {
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("abf2ef93-ccf9-4f79-906f-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", href);
});

async function open(mode: Mode, options = "ready&historyTask=1") {
  const prefix = mode === "compare" ? "&historyCompare=" : "&historySources=";
  window.history.replaceState({}, "", "/?fleetFixture=history-index" + (mode === "index" ? "" : prefix + options));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await find("task-item-T-141"));
  const opener = await find("run-tools");
  opener.focus();
  fireEvent.click(opener);
  click("index-open");
  await find("index-source");
}

async function singleResult(text = "retry") {
  await open("index");
  change("index-source", "tasks");
  click("index-build");
  await confirm();
  await waitFor(() => expect(get("index-status")).toHaveTextContent("Ready"), timeout);
  click("index-select-tasks");
  change("index-query", text);
  click("index-submit");
  await find("index-results");
}

async function crossResult(mode: "compare" | "sources", options?: string) {
  await open(mode, options);
  const area = mode === "compare" ? "history-" : "sources-";
  if (mode === "compare") change("index-source", "tasks");
  else click("sources-toggle");
  change(area + "peer", "run-" + peer);
  if (mode === "sources") change("sources-source", "tasks");
  click(area + "add");
  change(area + "query", "payment");
  click(area + "review-open");
  await find(area + "review");
  click(area + "approve");
  await confirm();
  if (mode === "sources") {
    await waitFor(() => expect(get("sources-approve")).toHaveTextContent("Task titles"), timeout);
    click("sources-approve");
    await confirm();
  }
  await find(area + "results");
}

function delay(kind: string) {
  let done!: () => void;
  const pending = new Promise<void>((resolve) => { done = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    const request = args?.request as { command?: string | { type: string; action?: { type: string } } } | undefined;
    const op = request?.command;
    if ((typeof op === "string" ? op : op?.action?.type ?? op?.type) === kind) await pending;
    return result;
  });
  return () => act(async () => { done(); });
}

it.each(modeTable)("opens a verified %s hit using just the previous authorization and restores keyboard focus", async (
  mode, area, suffix, target, title, check,
) => {
  if (mode === "index") await singleResult();
  else await crossResult(mode);
  const results = get(area + "-results");
  expect(results).toHaveTextContent(target);
  expect(results).not.toHaveTextContent(title);
  expect(results).toHaveTextContent("closes run tools");
  absent("history-task-" + mode + "-1-2");
  if (mode !== "index") absent("history-task-" + mode + "-1-1");
  const link = get("history-task-" + suffix);
  expect(link).toHaveAccessibleName("Open task " + target + " in the feed");
  const before = commands();
  const recheck = before.at(-1);
  const release = delay(check);
  link.focus();
  fireEvent.click(link);
  fireEvent.click(link);
  expect(link).toBeDisabled();
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  const fresh = commands().slice(before.length);
  expect(fresh).toEqual([mode === "index" ? { type: "status" } : recheck]);
  await release();
  await waitFor(() => expect(fleet.getState().selectedTaskId).toBe(target), timeout);
  expect(get("task-detail")).toHaveTextContent(title);
  absent("tools-close");
  absent(area + "-results");
  await waitFor(() => expect(get("run-tools")).toHaveFocus(), timeout);
  expect(actions().slice(before.length)).toEqual(mode === "index" ? [check] : [check, "clear"]);
});

it("can return to the original task without leaving the search open or losing focus", async () => {
  await singleResult("payment");
  expect(get(single)).toHaveAccessibleName("Open task T-141 in the feed");
  get(single).focus();
  click(single);
  await waitFor(() => expect(get("run-tools")).toHaveFocus(), timeout);
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  absent("tools-close");
});

it("keeps unprojected cross-run hits as identifiers even if a task arrives later", async () => {
  await crossResult("compare", "ready");
  expect(get("history-results")).toHaveTextContent("task-" + peer);
  absent("history-task-compare-2-1");
  const { tasks } = fleet.getState();
  act(() => fleet.setState({ tasks: [...tasks, { ...tasks[0], id: "task-" + peer, runId: "run-" + peer }] }));
  absent("history-task-compare-2-1");
  expect(actions()).toEqual(["status", "preview", "search", "check"]);
});

it("drops the search if an approved index disappears before opening the task, then permits a fresh search", async () => {
  await singleResult();
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration<HistorySnapshot>(cmd, args);
    return cmd === endpoint ? { ...result, indexes: [] } : result;
  });
  get(single).focus();
  click(single);
  expect(await find("index-error")).toHaveTextContent("index changed");
  expect(get("index-open")).toHaveFocus();
  absent("index-results");
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  invoke.mockImplementation(invokeOrchestration);
  click("index-open");
  await find("index-select-tasks");
  click("index-select-tasks");
  change("index-query", "retry");
  click("index-submit");
  expect(await find(single)).toBeEnabled();
});

it("withdraws a task link when a different selected source disappears during the check", async () => {
  await singleResult();
  change("index-source", "objective");
  click("index-build");
  await confirm();
  await find("index-select-objective");
  click("index-select-objective");
  expect(get("index-select-tasks")).toBeChecked();
  change("index-query", "payment");
  click("index-submit");
  expect(await find("index-results")).toHaveTextContent("run-billing-1");
  expect(get(single)).toHaveAccessibleName("Open task T-141 in the feed");
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration<HistorySnapshot>(cmd, args);
    return cmd === endpoint ? { ...result, indexes: result.indexes.filter((i) => i.source === "tasks") } : result;
  });
  click(single);
  expect(await find("index-error")).toHaveTextContent("index changed");
  absent("index-results");
  expect(get("tools-close")).toBeEnabled();
});

it.each(["dispatch", "duplicate", "other run", "subscription", "relock", "hidden", "query", "close"] as const)(
  "does not act on a late result after %s even when the original values return", async (loss) => {
    await singleResult();
    const release = delay("status");
    click(single);
    expect(get(single)).toBeDisabled();
    const { tasks, subscriptionId } = fleet.getState();
    const target = tasks.find((task) => task.id === "T-142")!;
    act(() => {
      if (loss === "close") click("tools-close");
      else if (loss === "query") change("index-query", "payment");
      else if (loss === "hidden") {
        const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
        document.dispatchEvent(new Event("visibilitychange"));
        hidden.mockRestore();
        document.dispatchEvent(new Event("visibilitychange"));
      } else if (loss === "subscription") {
        fleet.setState({ subscriptionId: "fresh" });
        fleet.setState({ subscriptionId });
      } else if (loss === "relock") {
        vault.setState({ state: "locked" });
        vault.setState({ state: "unlocked" });
      } else {
        const replacement = loss === "dispatch" ? { ...target, activeDispatchId: "next" }
          : { ...target, runId: "other" };
        fleet.setState({ tasks: loss === "duplicate" ? [...tasks, target] : tasks.map((t) => t === target ? replacement : t) });
        fleet.setState({ tasks });
      }
    });
    await release();
    absent(single);
    expect(fleet.getState().selectedTaskId).toBe("T-141");
    if (loss === "close") absent("tools-close");
    else if (loss !== "relock") expect(get("tools-close")).toBeEnabled();
  },
);

it("keeps run tools open during a budget read and cannot finish a superseded jump", async () => {
  await singleResult();
  const release = delay("status");
  click(single);
  const resume = delay("budget.status");
  expect(get("budget-read")).toBeEnabled();
  click("budget-read");
  expect(get("tools-close")).toBeDisabled();
  expect(get(single)).toBeDisabled();
  await release();
  expect(get("tools-close")).toBeDisabled();
  await resume();
  await waitFor(() => expect(get(single)).toBeEnabled(), timeout);
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  click(single);
  await waitFor(() => expect(fleet.getState().selectedTaskId).toBe("T-142"), timeout);
});

it.each(crossTable)("withdraws %s results on a failed check without sending another query", async (
  mode, area, suffix, _target, _title, check,
) => {
  await crossResult(mode, "revoked&historyTask=1");
  const before = commands().length;
  const link = get("history-task-" + suffix);
  link.focus();
  fireEvent.click(link);
  expect(await find(area + "-error")).toHaveAttribute("role", "alert");
  absent(area + "-results");
  expect(get(area + "-query")).toHaveFocus();
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  expect(actions().slice(before)).toEqual([check, "clear"]);
});

it.each(crossTable)("cannot follow an expired %s approval even when its last check succeeded", async (
  mode, area, suffix, _target, _title, check,
) => {
  await crossResult(mode);
  const release = delay(check);
  click("history-task-" + suffix);
  expect(actions().at(-1)).toBe(check);
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_001);
  await release();
  await find(area + "-error");
  absent(area + "-results");
  expect(fleet.getState().selectedTaskId).toBe("T-141");
});

it.each(crossTable)("ignores a delayed %s navigation check if the original capability briefly disappears", async (
  mode, area, suffix, _target, _title, check,
) => {
  await crossResult(mode);
  const release = delay(check);
  click("history-task-" + suffix);
  expect(actions().at(-1)).toBe(check);
  const { capabilities } = fleet.getState();
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((capability) => capability !== "history." + mode) });
    fleet.setState({ capabilities });
  });
  await release();
  absent(area + "-results");
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  expect(get("tools-close")).toBeEnabled();
  expect(actions().at(-1)).toBe("clear");
});
