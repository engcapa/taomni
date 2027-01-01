import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const get = (name: string) => screen.getByTestId("fleet-diff-" + name);
const find = (name: string) => screen.findByTestId("fleet-diff-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-diff-" + name)).toBeNull();
const click = (name: string) => fireEvent.click(get(name));
const select = (which: "start" | "end", value: string) => {
  fireEvent.change(get("reanchor-" + which), { target: { value } });
};
const reviews = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command.startsWith("review.") ? [args.request] : []);
const reads = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=diff-reanchor");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function open() {
  render(<AgentsPlatformView />);
  await find("outdated-compare");
}

function choose() {
  click("reanchor-open");
  select("start", "4");
  select("end", "5");
  expect(get("reanchor-save")).toBeEnabled();
}

it("compares a direct rename, requires a fresh modified-side range and creates exactly one unsent draft", async () => {
  await open();
  expect(get("renamed")).toHaveTextContent("src/payments/callback.ts");
  expect(get("reanchor-old").textContent).toBe("  const key = event.id;\n  check(key);");
  expect(get("reanchor-current").textContent).toBe("  const key = payment.id;\n  check(key);");
  click("line-5");
  click("reanchor-open");
  expect(get("reanchor-start")).toHaveFocus();
  expect(get("reanchor-start")).toHaveValue("");
  expect(get("reanchor-end")).toBeDisabled();
  expect(get("reanchor-save")).toBeDisabled();
  expect(get("line-5")).toBeDisabled();
  expect(get("reanchor-current")).toHaveTextContent("Choose both ends");
  expect(get("reanchor-start")).not.toHaveTextContent("event.id");
  expect(get("reanchor-start")).not.toHaveTextContent("removed");
  expect(get("reanchor-start")).toHaveTextContent("L3 · check(key)");
  expect(get("reanchor-start")).toHaveTextContent("L5 · check(key)");
  select("start", "5");
  expect(get("reanchor-end")).not.toHaveTextContent("L4");
  select("end", "5");
  expect(get("reanchor-range")).toHaveTextContent("L5–L5");
  select("start", "4");
  expect(get("reanchor-end")).toHaveValue("");
  expect(get("reanchor-save")).toBeDisabled();
  select("end", "5");
  expect(get("reanchor-current").textContent).toBe("  update(key);\n  check(key);");
  expect(reviews()).toEqual([]);
  click("reanchor-save");
  expect(await find("reanchor-status")).toHaveTextContent("The batch has not been sent.");
  expect(get("reanchor-status")).toHaveFocus();
  expect(get("annotation-draft")).toHaveTextContent("L4–L5");
  expect(get("annotation-draft")).toHaveTextContent("Check the callback key.");
  expect(get("send-batch")).toBeEnabled();
  expect(get("viewed-toggle")).toHaveAttribute("aria-pressed", "false");
  absent("annotation-outdated");
  absent("annotation-sent");
  const [old, draft] = fleet.getState().annotations;
  expect(old).toMatchObject({ id: "outdated-payment", status: "resolved", revision: "2", snapshotId: "snap-original" });
  expect(draft.id).not.toBe(old.id);
  expect(reviews()).toHaveLength(1);
  expect(reviews()[0].command).toBe("review.annotate");
  expect(reviews()[0].params).toEqual({
    id: draft.id, generation: fleet.getState().generation, taskId: "T-141", snapshotId: "snap-current",
    filePath: "src/payments/callback_v2.ts", startLine: 4, endLine: 5,
    baseBlob: "b".repeat(40), reviewedBlob: "d".repeat(40),
    reanchor: {
      id: "outdated-payment", revision: "1", snapshotId: "snap-original", filePath: "src/payments/callback.ts",
      baseBlob: "a".repeat(40), reviewedBlob: "c".repeat(40), startLine: 2, endLine: 3, body: "Check the callback key.",
    },
  });
});

it("cancels without losing keyboard focus, ignores IME Escape, and can resolve the original alone", async () => {
  setLocale("zh-CN");
  await open();
  choose();
  expect(get("reanchor-save")).toHaveTextContent("解决并创建草稿");
  fireEvent.keyDown(get("reanchor-end"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(get("reanchor-end"), { key: "Escape", keyCode: 229 });
  expect(get("reanchor-end")).toHaveValue("5");
  fireEvent.keyDown(get("reanchor-end"), { key: "Escape" });
  expect(get("reanchor-open")).toHaveFocus();
  click("reanchor-open");
  expect(get("reanchor-start")).toHaveValue("");
  click("reanchor-cancel");
  expect(get("reanchor-open")).toHaveFocus();
  expect(reviews()).toEqual([]);
  click("resolve-note");
  expect(await find("reanchor-status")).toHaveTextContent("原批注已解决，未创建新草稿。");
  absent("annotation-outdated");
  absent("annotation-draft");
  absent("send-batch");
  expect(reviews()).toHaveLength(1);
  expect(reviews()[0].command).toBe("review.resolve");
  expect(reviews()[0].params).toEqual({
    taskId: "T-141", generation: fleet.getState().generation, id: "outdated-payment", revision: "1",
    snapshotId: "snap-original", currentSnapshotId: "snap-current",
  });
});

it("drops an explicit range across a transient grant, principal, subscription, generation, window or input change", async () => {
  await open();
  const initial = fleet.getState();
  const before = vault.getState();
  for (const change of [
    { capabilities: ["plan-review", "diff-review"] }, { capabilities: ["diff.reanchor", "plan-review"] },
    { capabilities: ["diff.reanchor", "diff-review"] }, { generation: "later" }, { windowLabel: "detached-2" },
    { subscriptionId: "other" }, { selectedTaskId: "T-142" }, { connected: false },
    { annotations: initial.annotations.map((row) => ({ ...row, body: "replaced" })) },
    { tasks: structuredClone(initial.tasks) },
    { runs: initial.runs.map((run) => ({ ...run, state: "frozen" as const })) },
  ]) {
    choose();
    const stale = get("reanchor-save");
    act(() => { fleet.setState(change); fleet.setState(initial); });
    absent("reanchor-start");
    fireEvent.click(stale);
    expect(reviews()).toEqual([]);
  }
  for (const change of [
    { state: "locked" as const }, { state: "empty" as const }, { requiresUnlock: true },
    { transitionPending: true }, { securityEpoch: before.securityEpoch + 1 },
  ]) {
    choose();
    act(() => { vault.setState(change); vault.setState(before); });
    absent("reanchor-start");
  }
  act(() => fleet.setState({ capabilities: ["plan-review", "diff-review"] }));
  absent("outdated-compare");
  absent("resolve-note");
  absent("reanchor-open");
  expect(reviews()).toEqual([]);
});

it("keeps resolution when original lines are unverifiable and refuses legacy cross-snapshot writes", async () => {
  await open();
  const note = fleet.getState().annotations[0];
  act(() => fleet.setState({ annotations: [{ ...note, originalSnippet: null }] }));
  expect(get("reanchor-old")).toHaveTextContent("could not be verified");
  expect(get("resolve-note")).toBeEnabled();
  absent("reanchor-open");
  const legacy = { ...note, revision: undefined };
  act(() => fleet.setState({ annotations: [legacy] }));
  expect(get("reanchor-old")).toHaveTextContent("event.id");
  absent("resolve-note");
  absent("reanchor-open");
});

it("coalesces pending writes and ignores a late success after transient Vault loss without refreshing", async () => {
  await open();
  choose();
  const count = reads();
  let finish!: () => void;
  invoke.mockImplementationOnce((_cmd, args) => new Promise((resolve) => {
    finish = () => resolve({ ok: true, requestId: args.request.requestId, result: { taskId: "T-141" } });
  }));
  click("reanchor-save");
  expect(get("reanchor-save")).toBeDisabled();
  click("reanchor-save");
  expect(reviews()).toHaveLength(1);
  const epoch = vault.getState().securityEpoch;
  act(() => { vault.setState({ securityEpoch: epoch + 1 }); vault.setState({ securityEpoch: epoch }); });
  await act(async () => finish());
  absent("reanchor-status");
  absent("reanchor-save");
  absent("annotation-draft");
  expect(reads()).toBe(count);
  expect(reviews()).toHaveLength(1);
});

it("does not repeat an ambiguous receipt, and requires a fresh read before choosing again", async () => {
  await open();
  choose();
  const count = reads();
  invoke.mockImplementationOnce(async (_cmd, args) => ({
    ok: true, requestId: args.request.requestId, result: { taskId: "T-141" }, error: { code: "CONFLICT" },
  }));
  click("reanchor-save");
  expect(await find("reanchor-status")).toHaveTextContent("Could not verify");
  expect(get("reanchor-open")).toBeDisabled();
  expect(get("resolve-note")).toBeDisabled();
  expect(reads()).toBe(count);
  await act(async () => fleet.getState().refresh());
  await waitFor(() => expect(get("reanchor-open")).toBeEnabled());
  absent("reanchor-status");
  expect(reviews()).toHaveLength(1);
});

it("checks the newly subscribed draft and old revision independently of a successful IPC receipt", async () => {
  await open();
  choose();
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    if (cmd === "orchestration_subscribe") {
      value.annotations = value.annotations?.map((row) => row.status === "draft" ? { ...row, endLine: 6 } : row);
    }
    return value;
  });
  click("reanchor-save");
  expect(await find("reanchor-status")).toHaveTextContent("Could not verify");
  expect(get("send-batch")).toBeDisabled();
  expect(reviews()).toHaveLength(1);
});

it("rejects a defaulted main window and retained notes when the new raw subscription omits them", async () => {
  await open();
  const subscription = async () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const noLabel = await subscription();
  delete noLabel.windowLabel;
  invoke.mockResolvedValueOnce(noLabel);
  await act(async () => fleet.getState().refresh());
  expect(fleet.getState().windowLabel).toBe("main");
  expect(fleet.getState().capabilities).not.toContain("diff.reanchor");
  absent("outdated-compare");
  await act(async () => fleet.getState().refresh());
  choose();
  const noNotes = await subscription();
  delete noNotes.annotations;
  invoke.mockImplementation(async (cmd, args) =>
    cmd === "orchestration_subscribe" ? noNotes : invokeOrchestration(cmd, args));
  click("reanchor-save");
  await waitFor(() => expect(fleet.getState().capabilities).not.toContain("diff.reanchor"));
  expect(fleet.getState().annotations[0].status).toBe("outdated");
  absent("reanchor-status");
  absent("outdated-compare");
  absent("reanchor-open");
  expect(reviews()).toHaveLength(1);
});

it("uses the shared combobox for longer ranges and handles one keyboard layer at a time", async () => {
  await open();
  const tasks = fleet.getState().tasks.map((task) => task.id !== "T-141" || !task.review ? task : {
    ...task, review: {
      ...task.review, lines: Array.from({ length: 24 }, (_, index) => ({
        line: index + 1, kind: "add" as const, text: "row " + (index + 1),
      })),
    },
  });
  act(() => fleet.setState({ tasks }));
  click("reanchor-open");
  const start = get("reanchor-start");
  expect(start).toHaveFocus();
  expect(start).toHaveAttribute("role", "combobox");
  fireEvent.keyDown(start, { key: "End" });
  expect(start).toHaveAttribute("aria-expanded", "true");
  expect(get("reanchor-start-options")).toHaveTextContent("row 24");
  fireEvent.keyDown(start, { key: "Escape" });
  expect(start).toHaveAttribute("aria-expanded", "false");
  expect(start).toHaveAttribute("data-value", "");
  fireEvent.keyDown(start, { key: "End" });
  fireEvent.keyDown(start, { key: "Enter" });
  expect(start).toHaveAttribute("data-value", "24");
  select("end", "24");
  expect(get("reanchor-current").textContent).toBe("row 24");
  fireEvent.keyDown(start, { key: "Escape" });
  expect(get("reanchor-open")).toHaveFocus();
  expect(reviews()).toEqual([]);
});
