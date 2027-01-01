import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../../stores/workspacePlatformStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { chooseLink, useFeedView } from "../feedView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const workspaceId = workspace.getState().activeWorkspaceId;
const originalVault = vault.getState();
const field = (id: string) => screen.getByTestId("fleet-" + id);
const missing = (id: string) => expect(screen.queryByTestId("fleet-" + id)).toBeNull();
const pick = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const rows = () => screen.queryAllByTestId(/^fleet-task-item-/).map((el) => el.dataset.testid?.slice(16));
const tree = "wt-disp-" + "a".repeat(32);
const pr = "Demo/Billing#71";
const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
const refresh = () => act(async () => { await fleet.getState().refresh(); });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked", requiresUnlock: false, transitionPending: false });
  window.history.replaceState({}, "", "/?fleetFixture=feed-links");
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  workspace.setState({ activeWorkspaceId: workspaceId });
  vault.setState(originalVault);
});

async function open() {
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(field("feed-links-toggle"));
}

it("combines exact registered keys with Run, text and status without changing task details or opening a repository", async () => {
  await open();
  expect(fleet.getState().tasks.every((row) => !Object.hasOwn(row, "feedLinks"))).toBe(true);
  expect(field("feed-links-toggle")).toHaveAttribute("aria-expanded", "true");
  invoke.mockClear();
  fireEvent.click(field("task-item-T-142"));
  pick("question-input", "Still local");
  pick("feed-pr", "Demo/billing#71");
  expect(rows()).toEqual(["T-142"]);
  pick("feed-pr", pr);
  expect(rows()).toEqual(["T-141"]);
  expect(field("question-input")).toHaveValue("Still local");
  pick("feed-worktree", tree);
  fireEvent.click(field("filter-running"));
  fireEvent.click(field("feed-run-current"));
  expect(field("feed-run-id")).toHaveValue("run-billing-1");
  pick("feed-search", "repo:billing");
  await waitFor(() => expect(rows()).toEqual(["T-141"]));
  pick("feed-worktree", "wt-disp-" + "b".repeat(32));
  expect(field("feed-empty")).toBeVisible();
  fireEvent.click(field("feed-links-clear"));
  expect(field("feed-links-toggle")).toHaveFocus();
  expect(field("feed-run-id")).toHaveValue("run-billing-1");
  expect(field("feed-search")).toHaveValue("repo:billing");
  await waitFor(() => expect(rows()).toEqual(["T-141", "T-143"]));
  pick("feed-pr", "Demo/Checkout#4");
  fireEvent.click(field("feed-reset"));
  expect(rows()).toHaveLength(6);
  expect(field("feed-search")).toHaveFocus();
  expect(field("feed-pr")).toHaveValue("");
  expect(field("question-input")).toHaveValue("Still local");
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_request")).toBe(false);
});

it("retains choices on an authenticated subscription refresh, but clears only a lost association", async () => {
  await open();
  pick("feed-worktree", tree);
  pick("feed-pr", pr);
  const original = fleet.getState();
  await refresh();
  expect(fleet.getState().subscriptionId).not.toBe(original.subscriptionId);
  expect(field("feed-worktree")).toHaveValue(tree);
  expect(field("feed-pr")).toHaveValue(pr);
  act(() => chooseLink(original.feedRegistry!, "pullRequest", "Demo/Checkout#4"));
  expect(field("feed-pr")).toHaveValue(pr);
  const next = await snapshot();
  next.tasks.find((row) => row.id === "T-141")!.feedLinks!.pullRequests = [];
  invoke.mockResolvedValueOnce(next);
  await refresh();
  expect(field("feed-pr")).toHaveValue("");
  expect(field("feed-worktree")).toHaveValue(tree);
  expect(screen.getByText("A registration changed. Its filter was cleared.")).toBeVisible();
  expect(rows()).toEqual(["T-141"]);
  expect(document.body.textContent).not.toContain(pr);
});

it("uses explicit jumps and newly selected plans to clear conflicting links, keeping filters when a new modal is cancelled", async () => {
  await open();
  pick("feed-pr", pr);
  fireEvent.click(field("tab-usage"));
  fireEvent.click(field("tab-feed"));
  expect(field("feed-pr")).toHaveValue(pr);
  act(() => { window.dispatchEvent(new CustomEvent("taomni:fleet-feed-select", { detail: { taskId: "T-147" } })); });
  expect(field("task-item-T-147")).toHaveAttribute("aria-selected", "true");
  expect(field("feed-pr")).toHaveValue("");
  pick("feed-worktree", tree);
  act(() => { fleet.getState().setNewRunOpen(true); fleet.getState().setNewRunOpen(false); });
  expect(field("feed-worktree")).toHaveValue(tree);
  act(() => fleet.setState({ selectedTaskId: "T-143", compactDetail: true }));
  expect(field("feed-worktree")).toHaveValue("");
  expect(field("task-item-T-143")).toHaveAttribute("aria-selected", "true");
});

it.each(["vault", "workspace", "window", "disconnect", "subscription", "permission", "generation"])(
  "does not revive private choices after a same-batch %s change or replay the stale subscription", async (kind) => {
    await open();
    pick("feed-worktree", tree);
    const original = fleet.getState();
    const { windowLabel, connected, subscriptionId, capabilities, generation } = original;
    act(() => {
      if (kind === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      } else if (kind === "workspace") {
        workspace.setState({ activeWorkspaceId: "different-workspace" });
        workspace.setState({ activeWorkspaceId: workspaceId });
      } else {
        if (kind === "window") fleet.setState({ windowLabel: "detached" });
        if (kind === "disconnect") fleet.setState({ connected: false });
        if (kind === "subscription") fleet.setState({ subscriptionId: "sub-" + "f".repeat(32) });
        if (kind === "permission") fleet.setState({ capabilities: [] });
        if (kind === "generation") fleet.setState({ generation: "different" });
        fleet.setState({ windowLabel, connected, subscriptionId, capabilities, generation });
      }
      fleet.setState({ feedRegistry: original.feedRegistry });
    });
    missing("feed-links-toggle");
    expect(fleet.getState().feedRegistry).toBeNull();
    expect(useFeedView.getState().links.worktree).toBe("");
    expect(document.body.textContent).not.toContain(tree);
    expect(rows()).toHaveLength(6);
    await refresh();
    expect(field("feed-links-toggle")).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(field("feed-links-toggle"));
    expect(field("feed-worktree")).toHaveValue("");
  },
);

it("accepts updated public tasks but strips private links from late and legacy snapshots", async () => {
  await open();
  const next = await snapshot();
  next.tasks[0].title = "Updated public task";
  let complete!: (result: OrchestrationSubscriptionSnapshot) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  let inFlight!: Promise<void>;
  act(() => {
    inFlight = fleet.getState().refresh();
    vault.setState({ state: "locked" });
    vault.setState({ state: "unlocked" });
  });
  await act(async () => { complete(next); await inFlight; });
  expect(field("task-item-T-141")).toHaveTextContent("Updated public task");
  missing("feed-links-toggle");
  const legacy = await snapshot();
  delete legacy.windowLabel;
  invoke.mockResolvedValueOnce(legacy);
  await refresh();
  expect(fleet.getState().windowLabel).toBe("main");
  expect(fleet.getState().capabilities).not.toContain("feed.links");
  missing("feed-links-toggle");
  await refresh();
  expect(field("feed-links-toggle")).toBeEnabled();
  cleanup();
  expect(fleet.getState().feedRegistry).toBeNull();
});

it("shows real truncation flags in both languages and uses keyboard navigation for longer choices", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=feed-links&feedLinks=limits");
  await open();
  expect(field("feed-links-more")).toHaveTextContent("16 most recent worktrees");
  const select = field("feed-worktree");
  expect(select).toHaveAttribute("role", "combobox");
  act(() => select.focus());
  fireEvent.keyDown(select, { key: "ArrowDown" });
  fireEvent.keyDown(select, { key: "End" });
  fireEvent.keyDown(select, { key: "Enter" });
  expect(rows()).toEqual(["T-143"]);
  expect(select).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(field("feed-links-more")).toHaveTextContent("16 个拉取请求");
  expect(select).toHaveAccessibleName("工作树 ID");
  expect(select).toHaveFocus();
});

it("clears the old range selection on paging without losing keyboard focus or other filters", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=feed-links&feedLinks=ranges");
  await open();
  const selector = field("feed-pr");
  fireEvent.click(selector);
  fireEvent.keyDown(selector, { key: "End" });
  fireEvent.keyDown(selector, { key: "Enter" });
  expect(rows()).toEqual(["T-extra"]);
  fireEvent.click(field("filter-running"));
  const range = field("feed-pr-range");
  act(() => range.focus());
  act(() => setLocale("zh-CN"));
  expect(range).toHaveAccessibleName("GitHub 拉取请求范围");
  pick("feed-pr-range", "100");
  expect(range).toHaveFocus();
  expect(field("feed-pr")).toHaveAttribute("data-value", "");
  expect(field("filter-running")).toHaveAttribute("aria-selected", "true");
  fireEvent.click(field("feed-pr"));
  expect(field("feed-pr-options")).toHaveTextContent("Demo/Project111#1");
  expect(field("feed-pr-options")).not.toHaveTextContent("Demo/Project099#1");
  fireEvent.keyDown(field("feed-pr"), { key: "Escape" });
  missing("feed-pr-options");
});
