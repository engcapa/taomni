import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { selectedDirectory } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=selected-directory";
const prefix = "fleet-selected-list-";
const endpoint = "orchestration_workspace_job";
const id = (key: string) => screen.getByTestId(prefix + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId(prefix + key);
const absent = (key: string) => screen.queryByTestId(prefix + key);
const requests = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === endpoint && args?.request?.command?.type === "selectedList"
  && args.request.command.selection.step.type === type).map(([, args]) => args.request);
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

async function open(extra = "", hiddenBeforeFirstOpen = false) {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  const originalTask = await screen.findByTestId("fleet-task-item-T-141");
  if (hiddenBeforeFirstOpen) expect(requests("history")).toHaveLength(0);
  fireEvent.click(originalTask);
  await waitFor(() => expect(id("folder")).toBeEnabled());
  expect(id("inspect")).toBeDisabled();
  expect(requests("inspect")).toHaveLength(0);
}

function select(relative = "manual", kind = "regular-file", maximum = "2") {
  change("folder", relative);
  change("kind", kind);
  change("max", maximum);
}

async function preview() {
  select();
  click("inspect");
  await shown("names");
  expect(id("discard")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(absent("folder")).toBeNull();
}

function agree() {
  click("public");
  expect(id("allow")).toBeDisabled();
  click("once");
  expect(id("allow")).toBeEnabled();
  click("public");
  expect(id("allow")).toBeDisabled();
  click("public");
  click("allow");
}

it("keeps a dedicated plan and approval, with no names, no general directory listing and no file stat", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const plan = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  plan("new-run-objective", "Review public names");
  plan("new-run-project", "sample");
  plan("new-run-scope", "read");
  plan("request-job", selectedDirectory);
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(selectedDirectory);
  expect(other("plan-scope")).not.toHaveTextContent("fs.stat");
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((t) => t.planOnly)!.runId;
  for (const scope of [["worktree:read", "fs.list"], ["worktree:read", "fs.stat"], [selectedDirectory],
    ["worktree:read"], ["worktree:read", selectedDirectory, "fs.list"]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "sample", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", selectedDirectory]));
  expect(requests("inspect")).toEqual([]);
  expect(requests("start")).toEqual([]);
});

it("requires explicit bounds, rejects traversal and never releases a prefix of an over-limit inventory", async () => {
  await open();
  select("../manual");
  expect(id("invalid")).toHaveTextContent("Avoid paths");
  expect(id("inspect")).toBeDisabled();
  change("folder", "manual");
  change("kind", "");
  expect(id("inspect")).toBeDisabled();
  change("kind", "regular-file");
  change("max", "");
  expect(id("inspect")).toBeDisabled();
  change("max", "33");
  expect(id("inspect")).toBeDisabled();
  expect(id("max")).toHaveAttribute("aria-invalid", "true");
  fireEvent.blur(id("max"));
  expect(id("max")).toHaveValue(32);
  expect(id("clamped")).toHaveTextContent("Limit adjusted to 32");
  change("max", "1");
  click("inspect");
  expect(await shown("notice")).toHaveTextContent("Could not verify a complete list");
  expect(id("folder")).toHaveFocus();
  expect(document.body.textContent).not.toContain("Alpha.c");
  change("max", "2");
  click("inspect");
  expect(await shown("names")).toHaveTextContent("Alpha.c");
  expect(id("names")).toHaveTextContent("z.txt");
  expect(id("names")).not.toHaveTextContent("examples");
  expect(requests("start")).toEqual([]);
});

it("sends the complete original set with two choices and withdraws only the unclaimed operation", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("model provider");
  await preview();
  expect(id("recipient")).toHaveTextContent("Worker Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("summary")).toHaveTextContent("manual · Regular files · 2 names · limit 2");
  const original = requests("inspect")[0].command.selection;
  expect(original.step).toEqual({ type: "inspect", inspectNames: true,
    folder: { relative: "manual", kind: "regular-file", maximum: 2 } });
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(id("refresh")).toHaveFocus();
  expect(absent("names")).toBeNull();
  expect(absent("folder")).toBeNull();
  expect(id("history")).not.toHaveTextContent("manual");
  expect(id("history")).not.toHaveTextContent("Alpha.c");
  expect(requests("start")).toHaveLength(1);
  expect(requests("start")[0].command.selection).toEqual({ ...original, step: {
    type: "start", review: expect.any(String), digest: "d".repeat(64), folder: original.step.folder,
    names: ["Alpha.c", "z.txt"], publicNames: true, shareOnce: true,
  } });
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected list revoked"));
  expect(id("folder")).toHaveValue("");
  expect(id("max")).toHaveValue(null);
  expect(absent("revoke")).toBeNull();
  expect(requests("cancel")).toHaveLength(1);
});

it("supports root, direct directories and a confirmed empty set without inventing descendants", async () => {
  await open();
  select(".", "directory", "32");
  click("inspect");
  expect(await shown("names")).toHaveTextContent("manual");
  expect(id("names")).toHaveTextContent("empty");
  expect(id("names")).not.toHaveTextContent("README.md");
  click("discard");
  await waitFor(() => expect(id("folder")).toHaveFocus());
  select("manual", "directory", "1");
  click("inspect");
  expect(await shown("names")).toHaveTextContent("examples");
  expect(id("names")).not.toHaveTextContent("Alpha.c");
  click("discard");
  select("empty", "regular-file", "1");
  click("inspect");
  expect(await shown("names")).toHaveTextContent("No eligible names of this type");
  agree();
  await shown("revoke");
  expect(requests("start")[0].command.selection.step.names).toEqual([]);
  expect(requests("dismiss")).toHaveLength(2);
});

it("keeps Enter and Escape local, ignores composing keys and returns focus to the original field", async () => {
  await open();
  select();
  fireEvent.keyDown(id("folder"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("folder"), { key: "Escape", keyCode: 229 });
  expect(requests("inspect")).toHaveLength(0);
  expect(id("folder")).toHaveValue("manual");
  fireEvent.keyDown(id("folder"), { key: "Enter" });
  await shown("names");
  fireEvent.keyDown(id("discard"), { key: "Escape", isComposing: true });
  expect(id("names")).toBeVisible();
  fireEvent.keyDown(id("discard"), { key: "Escape" });
  expect(id("folder")).toHaveFocus();
  expect(absent("names")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("start")).toHaveLength(0);
});

it("ignores a delayed inspection after cancellation, even when a newer review has appeared", async () => {
  await open();
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  let first = true;
  invoke.mockImplementation(async (cmd, args) => {
    const answer = await invokeOrchestration(cmd, args);
    if (first && cmd === endpoint && args.request.command.selection.step.type === "inspect") {
      first = false;
      await pause;
    }
    return answer;
  });
  select();
  click("inspect");
  expect(await shown("cancel")).toBeEnabled();
  expect(id("inspect")).toHaveAttribute("aria-busy", "true");
  expect(id("folder")).toBeDisabled();
  click("cancel");
  expect(id("folder")).toHaveFocus();
  select("manual", "directory", "1");
  click("inspect");
  expect(await shown("names")).toHaveTextContent("examples");
  await act(async () => { release?.(); await pause; });
  await waitFor(() => expect(requests("dismiss")).toHaveLength(1));
  expect(id("names")).toHaveTextContent("examples");
  expect(id("names")).not.toHaveTextContent("Alpha.c");
  agree();
  await shown("revoke");
  expect(requests("start")[0].command.selection.step.names).toEqual(["examples"]);
});

it("requires manual readback for a lost start and withdrawal and never retries either decision", async () => {
  await open("&listLost=1&listCancelLost=1");
  await preview();
  agree();
  expect(await shown("notice")).toHaveTextContent("Delivery is uncertain");
  expect(absent("history")).toBeNull();
  expect(id("folder")).toBeDisabled();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Waiting for the original Worker");
  click("revoke");
  expect(await shown("notice")).toHaveTextContent("Delivery is uncertain");
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Uncollected list revoked");
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("does not turn a changed directory or an unconfirmed approval into a ready result", async () => {
  await open("&listChanged=1");
  await preview();
  agree();
  expect(await shown("notice")).toHaveTextContent("Delivery is uncertain");
  expect(absent("names")).toBeNull();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("No deliveries recorded");
  expect(absent("revoke")).toBeNull();
  expect(requests("start")).toHaveLength(1);
});

it("does not render malformed names or let a received status be withdrawn", async () => {
  await open("&listCorrupt=1");
  select();
  click("inspect");
  expect(await shown("notice")).toHaveTextContent("Could not verify");
  expect(document.body.textContent).not.toContain("../bad");
  expect(absent("names")).toBeNull();
  window.history.replaceState({}, "", path + "&listSplit=1");
  select();
  click("inspect");
  expect(await shown("notice")).toHaveTextContent("sensitive combination");
  expect(document.body.textContent).not.toContain("pass.md");
  expect(requests("start")).toEqual([]);
  window.history.replaceState({}, "", path + "&listConsumed=1");
  await preview();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("Collection recorded"));
  expect(absent("revoke")).toBeNull();
  expect(id("folder")).toBeEnabled();
});

it("permanently drops the review on a revocation even if a capability is restored within one paint", async () => {
  await open();
  await preview();
  click("public");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((c) => c !== selectedDirectory) });
    fleet.setState({ capabilities });
  });
  expect(absent("names")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  await preview();
  act(() => fleet.setState({ subscriptionId: "next" }));
  await waitFor(() => expect(id("folder")).toBeEnabled());
  expect(absent("names")).toBeNull();
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")[1].command.selection.subscriptionId).not.toBe("next");
});

it("clears consent on lock and never transfers an original review to the newly unlocked owner", async () => {
  await open();
  await preview();
  click("public");
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("names")).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("folder")).toBeEnabled());
  await preview();
  fireEvent.click(other("task-item-T-142"));
  expect(absent("names")).toBeNull();
  expect(requests("start")).toHaveLength(0);
  expect(requests("dismiss")).toHaveLength(2);
});

it("binds translated decisions to the same displayed recipient, even after the locale changes", async () => {
  await open();
  await preview();
  act(() => setLocale("zh-CN"));
  expect(id("scope")).toHaveTextContent("模型提供方");
  expect(id("names")).toHaveTextContent("Alpha.c");
  expect(id("summary")).toHaveTextContent("manual · 普通文件 · 共 2 项 · 上限 2 项");
  expect(id("recipient")).toHaveTextContent("Claude Code");
  expect(id("allow")).toBeDisabled();
  click("discard");
  expect(id("notice")).toHaveTextContent("已放弃选择");
});

it("clears an expired review without sending either of its two prior choices", async () => {
  await open("&listBrief=1");
  await preview();
  click("once");
  expect(await screen.findByTestId(prefix + "notice", {}, { timeout: 6000 })).toHaveTextContent("Review expired");
  expect(absent("names")).toBeNull();
  expect(requests("start")).toHaveLength(0);
}, 9000);

it.each(interruptions)("retires the reviewed disclosure permanently on transient %s loss", async (_name, interrupt) => {
  await open();
  await preview();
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
  expect(absent("names")).toBeNull();
  expect(absent("once")).toBeNull();
  expect(id("folder")).toHaveValue("");
  await preview();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("clears an outstanding delivery receipt on a transient owner loss and only reads it independently", async () => {
  await open();
  await preview();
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
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected list revoked"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("does not read back an acknowledgement from the interrupted owner after the panel returns", async () => {
  await open();
  await preview();
  const histories = requests("history").length;
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === endpoint && args?.request?.command?.selection?.step?.type === "start") await pause;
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
  expect(absent("names")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(requests("start")).toHaveLength(1);
});

it("dismisses the exact delayed inspection after Settings is opened and closed", async () => {
  await open();
  let release: (() => void) | undefined;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === endpoint && args?.request?.command?.selection?.step?.type === "inspect") await pause;
    return reply;
  });
  select();
  click("inspect");
  await shown("cancel");
  act(() => {
    fleet.setState({ settingsOpen: true });
    fleet.setState({ settingsOpen: false });
  });
  await act(async () => { release?.(); await pause; });
  await waitFor(() => expect(requests("dismiss")).toHaveLength(1));
  expect(requests("dismiss")[0].command.selection.subscriptionId)
    .toBe(requests("inspect")[0].command.selection.subscriptionId);
  expect(absent("names")).toBeNull();
  expect(id("folder")).toHaveValue("");
  expect(requests("start")).toHaveLength(0);
});

it("keeps independent history for the original nonrunnable task without offering a new disclosure", async () => {
  await open();
  await preview();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  const runs = fleet.getState().runs;
  const runId = fleet.getState().tasks.find((task) => task.id === "T-141")!.runId;
  act(() => fleet.setState({ runs: runs.map((run) => run.id === runId ? { ...run, state: "settled" as const } : run) }));
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(absent("folder")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(absent("revoke")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  act(() => fleet.setState({ runs }));
  await shown("revoke");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Uncollected list revoked"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it.each(["open and close", "same-paint opening"])("retires the exact disclosure on Automation %s", async (timing) => {
  await open();
  await preview();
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
  expect(absent("names")).toBeNull();
  expect(absent("public")).toBeNull();
  expect(absent("once")).toBeNull();
  expect(id("folder")).toHaveValue("");
  await preview();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("retires reviewed disclosure after actual narrow Back and reopening the same task", async () => {
  worktreeViewport(700);
  await open("", true);
  expect(requests("history")).toHaveLength(1);
  await preview();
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
  expect(absent("names")).toBeNull();
  expect(id("folder")).toHaveValue("");
  await preview();
  expect(id("public")).not.toBeChecked();
  expect(id("once")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
});

it("cannot reuse consent across a single-paint narrow Back and same-task return", async () => {
  worktreeViewport(680);
  await open("", true);
  expect(requests("history")).toHaveLength(1);
  await preview();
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
  expect(absent("names")).toBeNull();
  expect(absent("once")).toBeNull();
});

it("uses the exact 701px CSS boundary and retires review only when the detail becomes hidden", async () => {
  const viewport = worktreeViewport(701);
  await open();
  await preview();
  click("public");
  click("once");
  expect(id("allow")).toBeEnabled();
  act(() => fleet.setState({ compactDetail: false }));
  expect(id("names")).toBeVisible();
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
  expect(absent("names")).toBeNull();
  expect(absent("once")).toBeNull();
  await preview();
  expect(id("allow")).toBeDisabled();
});

it("preserves a visible original review across narrow selected detail and wide Back state", async () => {
  const viewport = worktreeViewport(1024);
  await open();
  await preview();
  click("public");
  click("once");
  act(() => viewport.resize(680));
  expect(fleet.getState().compactDetail).toBe(true);
  expect(id("allow")).toBeEnabled();
  act(() => {
    viewport.resize(1024);
    fleet.setState({ compactDetail: false });
  });
  expect(id("names")).toBeVisible();
  expect(id("allow")).toBeEnabled();
  expect(requests("dismiss")).toHaveLength(0);
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(requests("start")).toHaveLength(1);
  expect(requests("dismiss")).toHaveLength(0);
});
