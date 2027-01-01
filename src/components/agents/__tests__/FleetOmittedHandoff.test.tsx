import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../../stores/workspacePlatformStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const workspaceId = workspace.getState().activeWorkspaceId;
const item = (name: string) => screen.getByTestId("fleet-handoff-" + name);
const missing = (name: string) => expect(screen.queryByTestId("fleet-handoff-" + name)).toBeNull();
const press = (name: string) => act(async () => { fireEvent.click(item(name)); });
const pick = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const requests = (kind: string) => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" &&
  args.request.command === "handoff." + kind ? [args.request.params] : []);
const key = (value: string) => fireEvent.keyDown(item("omitted-batch"), { key: value });
const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  workspace.setState({ activeWorkspaceId: workspaceId });
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
});

async function review(mode = "on", includeRecent = true, budget = "1000") {
  window.history.replaceState({}, "", "/?fleetFixture=portable-handoff&inspectOmitted=" + mode);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-145"));
  await press("open");
  pick("target", "T-147");
  pick("purpose", "review");
  await press("portable");
  pick("budget", budget);
  await press("summary");
  if (includeRecent) await press("recent");
  await press("review");
  expect(item("preview")).toHaveFocus();
}

it("checks one omitted batch on demand, then hides the count without changing the preview or sending it", async () => {
  await review();
  expect(item("omitted-batch")).toHaveTextContent("Batch 5");
  expect(item("portable-counts")).toHaveTextContent("4 included, 28 omitted");
  expect(item("preview")).toHaveTextContent("918 of 1000 bytes");
  expect(requests("omitted")).toHaveLength(0);
  const before = await snapshot();
  act(() => item("omitted-check").focus());
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("Batch 5 · annotations 28");
  expect(item("omitted-check")).toHaveFocus();
  expect(item("preview")).not.toHaveTextContent(/reviewSent:|Example private|T-145|T-147|ho-|disp-147/);
  expect(requests("omitted")).toEqual([{
    handoffId: expect.stringMatching(/^ho-[a-f0-9]{32}$/), previewHash: expect.stringMatching(/^[a-f0-9]{64}$/),
    runId: "run-checkout-2", sourceTaskId: "T-145", sourceRevision: "1", targetThread: "T-147", itemId: "recent5",
  }]);
  await press("omitted-check");
  missing("omitted-result");
  expect(requests("omitted")).toHaveLength(1);
  const after = await snapshot();
  expect(after.watermarkSeq).toBe(before.watermarkSeq);
  expect(after.tasks.find((task) => task.id === "T-145")?.handoff)
    .toEqual(before.tasks.find((task) => task.id === "T-145")?.handoff);
  expect(requests("confirm")).toHaveLength(0);
  expect(item("approve")).toBeEnabled();
  await press("approve");
  expect(requests("confirm")).toHaveLength(1);
  expect(requests("confirm")[0].deliveryMode).toBe("native");
  expect(requests("confirm")[0]).not.toHaveProperty("itemId");
  expect(item("confirmed")).toHaveTextContent("local mailbox");
  missing("omitted");
});

it("supports keyboard selection of only omitted rows, Escape and the last batch in either locale", async () => {
  await review("on&portableSource=gemini");
  act(() => item("omitted-batch").focus());
  key("Enter");
  expect(item("omitted-batch-options").querySelectorAll('[role="option"]')).toHaveLength(28);
  key("End");
  key("Escape");
  missing("omitted-batch-options");
  expect(item("omitted-batch")).toHaveTextContent("Batch 5");
  expect(requests("confirm")).toHaveLength(0);
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("annotations 28");
  key("End");
  key("Enter");
  missing("omitted-result");
  expect(item("omitted-batch")).toHaveTextContent("Batch 32");
  expect(requests("omitted")).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("第 32 批");
  expect(item("omitted-result")).toHaveTextContent("1 条");
  expect(requests("omitted")[1].itemId).toBe("recent32");
  await act(async () => { fireEvent.keyDown(item("omitted-check"), { key: "Escape" }); });
  missing("omitted");
  expect(requests("confirm")).toHaveLength(1);
  expect(requests("confirm")[0].deliveryMode).toBe("revoke");
  expect(item("notice")).toHaveFocus();
});

it("uses a native selector for short tails and never requests a count on change alone", async () => {
  await review("on", true, "3000");
  const select = item("omitted-batch");
  expect(select.tagName).toBe("SELECT");
  expect(select.querySelectorAll("option").length).toBeLessThanOrEqual(12);
  pick("omitted-batch", "32");
  expect(requests("omitted")).toHaveLength(0);
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("Batch 32 · annotations 1");
});

it("keeps denial separate from delivery and permits only a new manual check", async () => {
  await review("denied");
  await press("omitted-check");
  expect(item("omitted-error")).toHaveTextContent("Could not verify");
  expect(item("preview")).not.toHaveTextContent(/PREVIEW_STALE|previewStale|Example private/i);
  missing("omitted-result");
  expect(requests("omitted")).toHaveLength(1);
  expect(requests("confirm")).toHaveLength(0);
  expect(item("revoke")).toBeEnabled();
  await press("omitted-check");
  expect(requests("omitted")).toHaveLength(2);
  await press("revoke");
  missing("omitted-error");
  missing("confirmed");
});

function delayCount() {
  let finish!: (value: unknown) => void;
  let response!: Promise<unknown>;
  invoke.mockImplementationOnce((cmd: string, args: Record<string, unknown>) => {
    response = invokeOrchestration(cmd, args);
    return new Promise((resolve) => { finish = resolve; });
  });
  return () => act(async () => { finish(await response); });
}

it("ignores late replies after changing the selected batch and never merges their counts", async () => {
  await review();
  const finish = delayCount();
  await press("omitted-check");
  expect(item("omitted-check")).toHaveAttribute("aria-disabled", "true");
  await press("omitted-check");
  expect(requests("omitted")).toHaveLength(1);
  key("End");
  key("Enter");
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("Batch 32 · annotations 1");
  await finish();
  expect(item("omitted-result")).toHaveTextContent("Batch 32 · annotations 1");
  expect(item("omitted-result")).not.toHaveTextContent("28");
  expect(requests("omitted").map((request) => request.itemId)).toEqual(["recent5", "recent32"]);
  expect(requests("confirm")).toHaveLength(0);
});

it("clears the selection on renewal, drops stale evidence and permits a fresh manual read of the same review", async () => {
  await review();
  const before = fleet.getState().subscriptionId;
  key("End");
  key("Enter");
  const finish = delayCount();
  await press("omitted-check");
  await act(async () => { await fleet.getState().refresh(); });
  expect(fleet.getState().subscriptionId).not.toBe(before);
  expect(item("omitted-batch")).toHaveTextContent("Batch 5");
  await finish();
  missing("omitted-result");
  expect(requests("omitted")).toHaveLength(1);
  await press("omitted-check");
  expect(item("omitted-result")).toHaveTextContent("annotations 28");
  await act(async () => { await fleet.getState().refresh(); });
  missing("omitted-result");
  expect(requests("omitted")).toHaveLength(2);
  expect(requests("confirm")).toHaveLength(0);
});

it.each(["workspace", "vault", "target", "source", "page", "subscription", "capability", "hidden", "settings"])(
  "removes verified and pending evidence on a transient %s change", async (kind) => {
    await review();
    await press("omitted-check");
    expect(item("omitted-result")).toHaveTextContent("annotations 28");
    const { capabilities, tasks, subscriptionId } = fleet.getState();
    const interrupt = () => act(() => {
      if (kind === "workspace") {
        workspace.setState({ activeWorkspaceId: "other-workspace" });
        workspace.setState({ activeWorkspaceId: workspaceId });
      } else if (kind === "vault") {
        vault.setState({ requiresUnlock: true });
        vault.setState({ requiresUnlock: false });
      } else if (kind === "hidden") {
        const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
        document.dispatchEvent(new Event("visibilitychange"));
        hidden.mockRestore();
        document.dispatchEvent(new Event("visibilitychange"));
      } else {
        if (kind === "target") fleet.setState({ tasks: tasks.map((row) => row.id === "T-147" ?
          { ...row, activeDispatchId: "replacement" } : row) });
        if (kind === "source") fleet.setState({ tasks: tasks.map((row) => row.id === "T-145" ?
          { ...row, revision: "2" } : row) });
        if (kind === "page") fleet.setState({ page: "usage" });
        if (kind === "subscription") fleet.setState({ subscriptionId: "sub-" + "f".repeat(32) });
        if (kind === "capability") fleet.setState({ capabilities: [] });
        if (kind === "settings") fleet.setState({ settingsOpen: true });
        fleet.setState({ tasks, page: "feed", capabilities, subscriptionId, settingsOpen: false });
      }
    });
    interrupt();
    missing("omitted-result");
    if (["settings", "capability"].includes(kind)) {
      const finish = delayCount();
      await press("omitted-check");
      interrupt();
      await finish();
      missing("omitted-result");
      missing("omitted-error");
    }
    expect(requests("confirm")).toHaveLength(0);
  },
);

it.each(["approve", "revoke"])("lets the owner %s while the independent read is still in flight", async (action) => {
  await review();
  const finish = delayCount();
  await press("omitted-check");
  expect(item(action)).toBeEnabled();
  await press(action);
  missing("omitted");
  await finish();
  missing("omitted-result");
  missing("omitted-error");
  expect(requests("confirm")).toHaveLength(1);
  expect(requests("confirm")[0].deliveryMode).toBe(action === "approve" ? "native" : "revoke");
});

it("drops a reply at the original deadline without extending or approving the handoff", async () => {
  await review();
  const finish = delayCount();
  await press("omitted-check");
  const now = Date.now();
  vi.spyOn(Date, "now").mockReturnValue(now + 120001);
  act(() => fleet.setState((state) => ({ tasks: [...state.tasks] })));
  await finish();
  missing("omitted");
  missing("omitted-result");
  missing("approve");
  expect(requests("confirm")).toHaveLength(0);
});

it("does not inherit a capability from an unidentified window even when the UI falls back to main", async () => {
  invoke.mockImplementationOnce(async () => {
    const raw = await snapshot();
    delete raw.windowLabel;
    return raw;
  });
  await review();
  expect(fleet.getState().windowLabel).toBe("main");
  expect(fleet.getState().capabilities).not.toContain("handoff.omitted");
  missing("omitted");
  expect(item("approve")).toBeEnabled();
  expect(requests("omitted")).toHaveLength(0);
});

it.each([
  ["legacy", true, "1000"], ["on", false, "1000"], ["on", true, "16000"],
] as const)("keeps the original preview with %s, recent=%s, budget=%s", async (access, recent, budget) => {
  await review(access, recent, budget);
  expect(item("preview")).toHaveTextContent("Verify checkout changes");
  expect(item("approve")).toBeEnabled();
  missing("omitted");
  expect(requests("omitted")).toHaveLength(0);
});
