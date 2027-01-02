import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { includeGraph } from "../../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { interruptions, worktreeViewport } from "./worktreeReviewOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=include-graph";
const prefix = "fleet-graph-";
const endpoint = "orchestration_workspace_job";
const id = (key: string) => screen.getByTestId(prefix + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId(prefix + key);
const absent = (key: string) => screen.queryByTestId(prefix + key);
const requests = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === endpoint && args?.request?.command?.type === "includeGraph"
  && args.request.command.graph.step.type === type).map(([, args]) => args.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", path);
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
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

const entries = "main.cpp\nsrc/check.cpp";

async function open(extra = "", hiddenBeforeFirstOpen = false) {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  const originalTask = await screen.findByTestId("fleet-task-item-T-141");
  if (hiddenBeforeFirstOpen) expect(requests("history")).toHaveLength(0);
  fireEvent.click(originalTask);
  await waitFor(() => expect(id("entries")).toBeEnabled());
  expect(id("inspect")).toBeDisabled();
  expect(requests("begin")).toHaveLength(0);
}

async function begin() {
  change("entries", entries);
  change("limit", "2");
  click("inspect");
  expect(await shown("next")).toHaveTextContent("src/adapter.hpp");
  expect(id("files")).toHaveTextContent("File not opened");
  expect(id("discard")).toHaveFocus();
  expect(absent("allow")).toBeNull();
  expect(absent("entries")).toBeNull();
}

async function complete() {
  await begin();
  click("read");
  await waitFor(() => expect(id("next")).toHaveTextContent("src/common/types.hpp"));
  expect(id("read")).toBeEnabled();
  expect(id("status")).toHaveTextContent("Partial graph");
  expect(absent("once")).toBeNull();
  click("read");
  expect(await shown("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
  expect(absent("next")).toBeNull();
  expect(id("status")).toHaveTextContent("All selected files checked");
  expect(id("files")).toHaveTextContent("Affected entry files · 1, 2");
  expect(id("files")).not.toHaveTextContent("File not opened");
  expect(id("recipient")).toHaveTextContent("Claude Code");
}

function agree() {
  click("public");
  expect(id("allow")).toBeDisabled();
  click("once");
  expect(id("allow")).toBeEnabled();
  click("allow");
}

it("offers an exclusive graph plan in the real run form before any source is read", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  for (const [key, value] of [
    ["new-run-objective", "Review includes"], ["new-run-project", "sample"], ["new-run-scope", "read"],
    ["request-job", includeGraph],
  ]) fireEvent.change(other(key), { target: { value } });
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(includeGraph);
  expect(other("plan-scope")).not.toHaveTextContent("fs.list");
  fireEvent.click(other("new-run-submit"));
  expect(await screen.findByTestId("fleet-approve-job")).not.toBeChecked();
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((t) => t.planOnly)!.runId;
  for (const scope of [["worktree:read"], [includeGraph], ["worktree:read", "fs.list_selected"],
    ["worktree:read", "lsp.references"], ["worktree:read", includeGraph, "workspace.build"]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "sample", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", includeGraph]));
  expect(requests("begin")).toEqual([]);
  expect(requests("start")).toEqual([]);
});

it("requires an exact entry set, declines path ambiguity and never exposes a truncated graph", async () => {
  await open();
  change("limit", "2");
  for (const invalid of ["main.cpp", "main.cpp\nMain.cpp", "main.cpp\n../file.cpp", "main.cpp\n/src/file.cpp"]) {
    change("entries", invalid);
    expect(id("entries")).toHaveAttribute("aria-invalid", "true");
    expect(id("inspect")).toBeDisabled();
    expect(id("invalid")).toHaveAttribute("role", "alert");
  }
  change("entries", entries);
  change("limit", "1");
  click("inspect");
  expect(await shown("notice")).toHaveTextContent("Could not verify every dependency");
  expect(id("entries")).toHaveFocus();
  expect(absent("files")).toBeNull();
  await complete();
  expect(requests("start")).toHaveLength(0);
});

it("requires one distinct decision per named header, then checks the entire graph and reads its receipt", async () => {
  await open();
  await complete();
  expect(requests("read").map((q) => q.command.graph.step.relative)).toEqual(["src/adapter.hpp", "src/common/types.hpp"]);
  const held = requests("read");
  expect(held[0].command.graph.step.review).not.toBe(held[1].command.graph.step.review);
  expect(id("files")).toHaveTextContent("Direct includes by number · 3, 4");
  expect(id("files")).toHaveTextContent("SHA-256");
  agree();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("Waiting for the original Worker");
  expect(id("refresh")).toHaveFocus();
  expect(absent("files")).toBeNull();
  expect(id("history")).not.toHaveTextContent("types.hpp");
  const request = requests("start")[0].command.graph.step;
  expect(request.graph.links).toEqual([[3, 4], [4], [4], []]);
  expect(request.graph.impacts).toEqual([[1], [1, 2]]);
  expect(request.publicGraph && request.shareOnce).toBe(true);
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected graph revoked"));
  expect(absent("revoke")).toBeNull();
  expect(id("entries")).toHaveValue("");
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("observes multiline input, IME, Escape and both language labels on the current review", async () => {
  await open();
  change("entries", entries);
  change("limit", "2");
  fireEvent.keyDown(id("entries"), { key: "Enter" });
  fireEvent.keyDown(id("entries"), { key: "Escape", keyCode: 229, isComposing: true });
  expect(id("entries")).toHaveValue(entries);
  expect(requests("begin")).toHaveLength(0);
  await complete();
  act(() => setLocale("zh-CN"));
  expect(id("files")).toHaveTextContent("受影响的入口编号 · 1, 2");
  expect(id("scope")).toHaveTextContent("模型提供方");
  click("once");
  fireEvent.keyDown(id("discard"), { key: "Escape", repeat: true });
  expect(id("once")).toBeChecked();
  fireEvent.keyDown(id("discard"), { key: "Escape" });
  expect(id("notice")).toHaveTextContent("已关闭本机复核");
  expect(id("entries")).toHaveFocus();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("start")).toHaveLength(0);
});

it("discards an in-flight header read and retires the exact late reply", async () => {
  await open();
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (cmd === endpoint && args?.request?.command?.graph?.step?.type === "read") await pause;
    return value;
  });
  await begin();
  click("read");
  expect(await shown("cancel")).toBeEnabled();
  expect(id("read")).toHaveAttribute("aria-busy", "true");
  click("cancel");
  expect(absent("files")).toBeNull();
  expect(id("entries")).toHaveFocus();
  await act(async () => { release?.(); await pause; });
  await waitFor(() => expect(requests("dismiss")).toHaveLength(1));
  expect(requests("dismiss")[0].command.graph.step.review).not.toBe(requests("read")[0].command.graph.step.review);
  expect(absent("read")).toBeNull();
  expect(requests("start")).toHaveLength(0);
});

it("requires a manual readback after either delivery acknowledgement is lost", async () => {
  await open("&graphLost=1&graphCancelLost=1&graphHistoryLost=1");
  await complete();
  agree();
  expect(await shown("notice")).toHaveTextContent("Delivery status is unknown");
  expect(absent("history")).toBeNull();
  expect(id("entries")).toBeDisabled();
  click("refresh");
  await waitFor(() => expect(id("notice")).toHaveTextContent("Could not verify delivery history"));
  expect(id("entries")).toBeDisabled();
  expect(absent("history")).toBeNull();
  expect(requests("start")).toHaveLength(1);
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Waiting for the original Worker");
  click("revoke");
  expect(await shown("notice")).toHaveTextContent("Delivery status is unknown");
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Uncollected graph revoked");
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("refuses a fabricated impact while retiring the exact returned preview", async () => {
  await open("&graphCorrupt=1");
  await begin();
  click("read");
  expect(await shown("notice")).toHaveTextContent("Could not verify every dependency");
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(requests("start")).toHaveLength(0);
});

it("does not infer release after a changed source and never silently retries it", async () => {
  await open("&graphChanged=1");
  await complete();
  agree();
  await shown("notice");
  click("refresh");
  expect(await shown("history")).toHaveTextContent("No deliveries recorded");
  expect(absent("revoke")).toBeNull();
  expect(requests("start")).toHaveLength(1);
});

it("never offers reversal of an operation recorded as consumed", async () => {
  await open("&graphConsumed=1");
  await complete();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("cannot be replayed"));
  expect(absent("revoke")).toBeNull();
  expect(id("entries")).toBeEnabled();
  expect(id("inspect")).toBeDisabled();
  expect(id("history").querySelectorAll("li")).toHaveLength(1);
});

it("drops a review on capability loss even when restored in one render", async () => {
  await open();
  await complete();
  click("public");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((v) => v !== includeGraph) });
    fleet.setState({ capabilities });
  });
  expect(absent("files")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  await begin();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(id("entries")).toBeEnabled());
  expect(requests("dismiss")[1].command.graph.subscriptionId).not.toBe("replacement");
  expect(requests("start")).toHaveLength(0);
});

it("closes pending authority on lock and switches tasks without recycling a review", async () => {
  await open();
  await begin();
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("files")).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("entries")).toBeEnabled());
  await begin();
  fireEvent.click(other("task-item-T-142"));
  expect(absent("files")).toBeNull();
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(2);
});

it("expires a partial graph without loading any additional header or sharing anything", async () => {
  await open("&graphBrief=1");
  await begin();
  expect(await screen.findByTestId(prefix + "notice", {}, { timeout: 6000 })).toHaveTextContent("review expired");
  expect(absent("files")).toBeNull();
  expect(requests("read")).toHaveLength(0);
  expect(requests("start")).toHaveLength(0);
}, 9000);

it("submits the local file review once with the platform chord only in the entry editor", async () => {
  await open();
  change("entries", entries);
  change("limit", "2");
  const mac = /Mac/.test(navigator.platform);
  const key = { key: "Enter", metaKey: mac, ctrlKey: !mac };
  expect(id("entries")).toHaveAttribute("aria-keyshortcuts", mac ? "Meta+Enter" : "Control+Enter");
  fireEvent.keyDown(id("limit"), key);
  fireEvent.keyDown(id("entries"), { ...key, keyCode: 229 });
  fireEvent.keyDown(id("entries"), { ...key, repeat: true });
  fireEvent.keyDown(id("entries"), { ...key, altKey: true });
  fireEvent.keyDown(id("entries"), { ...key, metaKey: !mac, ctrlKey: mac });
  expect(requests("begin")).toHaveLength(0);
  fireEvent.keyDown(id("entries"), key);
  fireEvent.keyDown(id("entries"), key);
  await shown("discard");
  expect(requests("begin")).toHaveLength(1);
  expect(requests("read")).toHaveLength(0);
  expect(requests("start")).toHaveLength(0);
});

it.each(interruptions)("retires the reviewed disclosure permanently on transient %s loss", async (_name, interrupt) => {
  await open();
  await complete();
  click("public");
  click("once");
  const stale = id("allow");
  expect(stale).toBeEnabled();
  act(() => {
    interrupt();
    stale.click();
  });
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(absent("once")).toBeNull();
  expect(id("entries")).toHaveValue("");
  await complete();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("clears an outstanding delivery receipt on a transient owner loss and only reads it independently", async () => {
  await open();
  await complete();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  const historyCalls = requests("history").length;
  act(() => {
    fleet.setState({ settingsOpen: true });
    fleet.setState({ settingsOpen: false });
  });
  expect(absent("history")).toBeNull();
  expect(absent("revoke")).toBeNull();
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 1550)); });
  expect(requests("history")).toHaveLength(historyCalls);
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected graph revoked"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("does not read back an acknowledgement from the interrupted owner after the panel returns", async () => {
  await open();
  await complete();
  const histories = requests("history").length;
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === endpoint && args?.request?.command?.graph?.step?.type === "start") await pause;
    return reply;
  });
  agree();
  expect(requests("start")).toHaveLength(1);
  act(() => {
    fleet.setState({ settingsOpen: true });
    fleet.setState({ settingsOpen: false });
  });
  await act(async () => { release?.(); await pause; });
  expect(absent("history")).toBeNull();
  expect(requests("history")).toHaveLength(histories);
  expect(absent("files")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(requests("start")).toHaveLength(1);
});

it("dismisses the new, exact delayed header ticket after Settings is opened and closed", async () => {
  await open();
  await begin();
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === endpoint && args?.request?.command?.graph?.step?.type === "read") await pause;
    return reply;
  });
  click("read");
  await shown("cancel");
  act(() => {
    fleet.setState({ settingsOpen: true });
    fleet.setState({ settingsOpen: false });
  });
  await act(async () => { release?.(); await pause; });
  await waitFor(() => expect(requests("dismiss")).toHaveLength(1));
  expect(requests("dismiss")[0].command.graph.step.review).not.toBe(requests("read")[0].command.graph.step.review);
  expect(absent("files")).toBeNull();
  expect(id("entries")).toHaveValue("");
  expect(requests("start")).toHaveLength(0);
});

it("keeps independent history for the original nonrunnable task without offering a new disclosure", async () => {
  await open();
  await complete();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  const runs = fleet.getState().runs;
  const runId = fleet.getState().tasks.find((task) => task.id === "T-141")!.runId;
  act(() => fleet.setState({ runs: runs.map((run) => run.id === runId ? { ...run, state: "settled" as const } : run) }));
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(absent("entries")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(absent("revoke")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  act(() => fleet.setState({ runs }));
  await shown("revoke");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected graph revoked"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it.each(["open and close", "same-paint opening"])("retires the exact disclosure on Automation %s", async (timing) => {
  await open();
  await complete();
  click("public");
  click("once");
  const stale = id("allow");
  expect(stale).toBeEnabled();
  const opener = screen.getByTestId("fleet-automation-open");
  if (timing === "same-paint opening") {
    act(() => {
      opener.click();
      stale.click();
    });
  } else fireEvent.click(opener);
  await screen.findByTestId("fleet-automation-modal");
  fireEvent.click(screen.getByTestId("fleet-automation-close"));
  await waitFor(() => expect(screen.queryByTestId("fleet-automation-modal")).toBeNull());
  const still = absent("allow");
  if (still) fireEvent.click(still);
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(absent("public")).toBeNull();
  expect(absent("once")).toBeNull();
  expect(id("entries")).toHaveValue("");
  await complete();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("retires reviewed disclosure after actual narrow Back and reopening the same task", async () => {
  worktreeViewport(700);
  await open("", true);
  expect(requests("history")).toHaveLength(1);
  await complete();
  click("public");
  click("once");
  expect(id("allow")).toBeEnabled();
  fireEvent.click(other("back-to-list"));
  expect(fleet.getState().compactDetail).toBe(false);
  fireEvent.click(other("task-item-T-141"));
  expect(fleet.getState().compactDetail).toBe(true);
  const still = absent("allow");
  if (still) fireEvent.click(still);
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(id("entries")).toHaveValue("");
  await complete();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("cannot reuse consent across a single-paint narrow Back and same-task return", async () => {
  worktreeViewport(680);
  await open("", true);
  expect(requests("history")).toHaveLength(1);
  await complete();
  click("public");
  click("once");
  const stale = id("allow");
  const back = other("back-to-list");
  const original = other("task-item-T-141");
  act(() => {
    back.click();
    original.click();
    stale.click();
  });
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(absent("once")).toBeNull();
});

it("uses the exact 701px CSS boundary and retires review only when the detail becomes hidden", async () => {
  const viewport = worktreeViewport(701);
  await open();
  await complete();
  click("public");
  click("once");
  expect(id("allow")).toBeEnabled();
  act(() => fleet.setState({ compactDetail: false }));
  expect(id("files")).toBeVisible();
  expect(id("allow")).toBeEnabled();
  expect(requests("dismiss")).toHaveLength(0);
  const stale = id("allow");
  act(() => {
    viewport.resize(700.5);
    viewport.resize(701);
    stale.click();
  });
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(1);
  expect(absent("files")).toBeNull();
  expect(absent("once")).toBeNull();
  await complete();
  expect(id("allow")).toBeDisabled();
});

it("preserves a visible original review across narrow selected detail and wide Back state", async () => {
  const viewport = worktreeViewport(1024);
  await open();
  await complete();
  click("public");
  click("once");
  act(() => viewport.resize(680));
  expect(fleet.getState().compactDetail).toBe(true);
  expect(id("allow")).toBeEnabled();
  act(() => {
    viewport.resize(1024);
    fleet.setState({ compactDetail: false });
  });
  expect(id("files")).toBeVisible();
  expect(id("allow")).toBeEnabled();
  expect(requests("dismiss")).toHaveLength(0);
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("dismiss")).toHaveLength(0);
});
