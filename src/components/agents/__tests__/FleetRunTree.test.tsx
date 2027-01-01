import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../../stores/workspacePlatformStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const originalWorkspace = workspace.getState().activeWorkspaceId;
const originalVault = vault.getState();
const field = (id: string) => screen.getByTestId("fleet-" + id);
const groups = () => screen.getAllByTestId("fleet-group");
const task = (n: number) => field("task-item-T-" + n);
const rows = () => screen.queryAllByTestId(/^fleet-task-item-/).map((el) => el.dataset.testid?.slice(16));
const type = (id: string, value: string) => fireEvent.change(field(id), { target: { value } });
const run = "run-billing-1";
const second = "run-checkout-2";

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked", requiresUnlock: false, transitionPending: false });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setLocale(locale);
  workspace.setState({ activeWorkspaceId: originalWorkspace });
  vault.setState(originalVault);
});

async function open() {
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
}

it("collapses one Run without changing the selected task or its draft", async () => {
  await open();
  expect(rows()).toEqual(["T-141", "T-142", "T-143", "T-145", "T-146", "T-147"]);
  fireEvent.click(task(142));
  type("question-input", "Do not send");
  const group = groups()[0];
  expect(group).toHaveAttribute("aria-expanded", "true");
  act(() => group.focus());
  fireEvent.click(group);
  expect(group).toHaveFocus();
  expect(group).toHaveAttribute("aria-expanded", "false");
  expect(rows()).toEqual(["T-145", "T-146", "T-147"]);
  expect(field("question-input")).toHaveValue("Do not send");
  act(() => setLocale("zh-CN"));
  expect(group).toHaveAccessibleName(/展开/);
  fireEvent.click(group);
  expect(task(142)).toHaveAttribute("aria-selected", "true");
  expect(field("question-input")).toHaveValue("Do not send");
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === "question.answer")).toHaveLength(0);
});

it("matches an exact Run ID together with status, repository and task search", async () => {
  await open();
  fireEvent.click(field("filter-running"));
  expect(rows()).toEqual(["T-141", "T-143", "T-147"]);
  type("feed-run-id", " " + second + " ");
  await waitFor(() => expect(rows()).toEqual(["T-147"]));
  type("feed-search", "repo:billing");
  await screen.findByTestId("fleet-feed-empty");
  type("feed-search", " cOdEx ");
  await waitFor(() => expect(rows()).toEqual(["T-147"]));
  type("feed-run-id", second.slice(0, -1));
  await screen.findByTestId("fleet-feed-empty");
  type("feed-search", "");
  type("feed-run-id", run);
  await waitFor(() => expect(rows()).toEqual(["T-141", "T-143"]));
  type("feed-run-id", run.toUpperCase());
  await screen.findByTestId("fleet-feed-empty");
  fireEvent.click(field("feed-reset"));
  expect(field("feed-search")).toHaveFocus();
  expect(rows()).toHaveLength(6);
  expect(field("feed-run-id")).toHaveValue("");
});

const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key });
const choose = (id: string) => act(() => {
  window.dispatchEvent(new CustomEvent("taomni:fleet-feed-select", { detail: { taskId: id } }));
});

it("navigates group and child rows with a single tree tab stop, separately from selection", async () => {
  await open();
  const tree = screen.getByRole("tree", { name: "Runs and tasks" });
  const [billing, checkout] = groups();
  act(() => task(141).focus());
  press("ArrowLeft");
  expect(billing).toHaveFocus();
  press("ArrowLeft");
  expect(billing).toHaveAttribute("aria-expanded", "false");
  expect(billing).toHaveAccessibleName(/Contains the current task/);
  press("ArrowDown");
  expect(checkout).toHaveFocus();
  press("ArrowUp");
  press("ArrowRight");
  expect(billing).toHaveAttribute("aria-expanded", "true");
  press("ArrowRight");
  expect(task(141)).toHaveFocus();
  press("End");
  expect(task(147)).toHaveFocus();
  press("PageUp");
  expect(task(141)).toHaveFocus();
  press("PageDown");
  expect(task(147)).toHaveFocus();
  press("Home");
  expect(billing).toHaveFocus();
  press("c");
  press("o");
  press("d");
  expect(task(142)).toHaveFocus();
  press("Home");
  press("i");
  expect(checkout).toHaveFocus();
  expect(tree.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  expect(task(141)).toHaveAttribute("aria-selected", "true");
  expect(task(146)).toHaveAttribute("aria-selected", "false");
});

it("keeps the fold and Run filter across same-owner refresh and Usage, revealing an inbound task", async () => {
  await open();
  fireEvent.click(field("feed-run-current"));
  await waitFor(() => expect(rows()).toEqual(["T-141", "T-142", "T-143"]));
  fireEvent.click(groups()[0]);
  await act(async () => { await fleet.getState().refresh(); });
  fireEvent.click(field("tab-usage"));
  fireEvent.click(field("tab-feed"));
  expect(groups()[0]).toHaveAttribute("aria-expanded", "false");
  expect(field("feed-run-id")).toHaveValue(run);
  choose("T-141");
  expect(field("feed-run-id")).toHaveValue("");
  expect(task(141)).toHaveAttribute("tabindex", "0");
  fireEvent.click(groups()[1]);
  fireEvent.click(field("feed-run-current"));
  type("feed-search", "repo:billing");
  fireEvent.click(field("filter-running"));
  choose("T-145");
  expect(task(145)).toHaveAttribute("aria-selected", "true");
  expect(task(145)).toHaveAttribute("tabindex", "0");
  expect(rows()).toHaveLength(6);
});

it.each(["atomic", "legacy"])("reveals the selected Run after %s plan creation", async (mode) => {
  await open();
  fireEvent.click(groups()[1]);
  fireEvent.click(field("feed-run-current"));
  await waitFor(() => expect(rows()).toHaveLength(3));
  act(() => fleet.getState().setNewRunOpen(true));
  if (mode === "legacy") {
    act(() => fleet.getState().setNewRunOpen(false));
    await act(async () => { await fleet.getState().refresh(); });
  }
  act(() => fleet.setState({ newRunOpen: false, compactDetail: true, selectedTaskId: "T-147" }));
  expect(field("feed-run-id")).toHaveValue("");
  expect(task(147)).toHaveAttribute("aria-selected", "true");
  expect(task(147)).toHaveAttribute("tabindex", "0");
});

it("does not consume unfinished IME input or clear the other field on Escape", async () => {
  await open();
  type("feed-search", "repo:billing");
  await waitFor(() => expect(rows()).toHaveLength(3));
  const exact = field("feed-run-id");
  fireEvent.compositionStart(exact);
  type("feed-run-id", second);
  fireEvent.keyDown(exact, { key: "Escape", keyCode: 229, isComposing: true });
  expect(exact).toHaveValue(second);
  expect(rows()).toHaveLength(3);
  fireEvent.compositionEnd(exact);
  await screen.findByTestId("fleet-feed-empty");
  fireEvent.keyDown(exact, { key: "Escape" });
  expect(exact).toHaveValue("");
  expect(field("feed-search")).toHaveValue("repo:billing");
  expect(rows()).toHaveLength(3);
});

it.each(["vault", "workspace", "generation", "window", "disconnect", "unsubscribe"])(
  "drops transient private filters and folds on a %s switch even in one React update", async (kind) => {
    await open();
    fireEvent.click(groups()[0]);
    type("feed-run-id", run);
    type("feed-search", "repo:billing");
    const { connected, windowLabel, generation, subscriptionId } = fleet.getState();
    act(() => {
      if (kind === "vault") {
        vault.setState({ state: "locked" });
        vault.setState({ state: "unlocked" });
      } else if (kind === "workspace") {
        workspace.setState({ activeWorkspaceId: "other" });
        workspace.setState({ activeWorkspaceId: originalWorkspace });
      } else {
        if (kind === "generation") fleet.setState({ generation: "next" });
        if (kind === "window") fleet.setState({ windowLabel: "other" });
        if (kind === "disconnect") fleet.setState({ connected: false });
        if (kind === "unsubscribe") fleet.setState({ subscriptionId: null });
        fleet.setState({ connected, windowLabel, generation, subscriptionId });
      }
    });
    expect(field("feed-run-id")).toHaveValue("");
    expect(field("feed-search")).toHaveValue("");
    expect(rows()).toHaveLength(6);
    expect(groups()[0]).toHaveAttribute("aria-expanded", "true");
  },
);

it("forgets a replaced Run and clears the controls on unmount", async () => {
  await open();
  fireEvent.click(groups()[0]);
  type("feed-run-id", run);
  act(() => fleet.setState(({ runs }) => ({
    runs: runs.map((row) => row.id === run ? { ...row, createdAtMs: row.createdAtMs + 1 } : row),
  })));
  expect(field("feed-run-id")).toHaveValue("");
  expect(rows()).toHaveLength(6);
  fireEvent.click(groups()[1]);
  type("feed-run-id", run);
  cleanup();
  await open();
  expect(field("feed-run-id")).toHaveValue("");
  expect(groups()[1]).toHaveAttribute("aria-expanded", "true");
});

it("materializes distant keyboard targets in the virtual tree without selecting them", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(64);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(320);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(120000);
  await open();
  const { tasks } = fleet.getState();
  const seed = tasks.find((task) => task.id === "T-147")!;
  act(() => fleet.setState({
    tasks: [...tasks, ...Array.from({ length: 1100 }, (_, i) => ({ ...seed, id: "T-big-" + i }))],
  }));
  expect(rows().length).toBeLessThan(80);
  act(() => task(141).focus());
  press("End");
  const last = await screen.findByTestId("fleet-task-item-T-big-1099");
  expect(last).toHaveFocus();
  expect(last).toHaveAttribute("aria-posinset", "1103");
  expect(last).toHaveAttribute("aria-setsize", "1103");
  press("Home");
  expect(groups()[0]).toHaveFocus();
  expect(fleet.getState().selectedTaskId).toBe("T-141");
  const checkout = groups()[1];
  fireEvent.click(checkout);
  expect(rows()).toEqual(["T-141", "T-142", "T-143"]);
  expect(checkout).toHaveFocus();
  press("ArrowRight");
  expect(groups()[1]).toHaveFocus();
  expect(groups()[1]).toHaveAttribute("aria-expanded", "true");
});
