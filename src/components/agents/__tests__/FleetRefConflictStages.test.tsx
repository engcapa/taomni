import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { transientArchivedOwnerLoss } from "./archivedOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1";
const legacy = "&retainedPackedConflicts=1&retainedConflicts=1&retainedPackedOfsConflicts=1&stageRecovery=1&conflictRecovery=1";
const ref = "&retainedPackedRefConflicts=1";
const all = legacy + ref;
const url = location.href;
const locale = getLocale();
const operations = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_artifact_retirement"
  && args.request.command.operation.type === "retainedPackedRefConflicts").map(([, args]) => args.request.command.operation);
const actions = () => operations().map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-ref-conflict-" + key);
const query = (key: string) => screen.queryByTestId("fleet-ref-conflict-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (n: number) => fireEvent.change(id("choice"), { target: { value: (id("choice") as HTMLSelectElement).options[n].value } });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  history.replaceState({}, "", url);
});

async function launch(flags = all) {
  history.replaceState({}, "", fixture + flags);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}

async function open(flags?: string) {
  await launch(flags);
  await click("open");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
}
async function inspect(n = 6) {
  select(n);
  await click("inspect");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("dialog-confirm")).toBeDisabled();
  expect(query("report")).toBeNull();
}
async function compare(n = 6) {
  await inspect(n);
  await click("consent");
  await click("dialog-confirm");
}

it("does not advertise the REF reader for loose/direct-packed/staging capabilities alone", async () => {
  await launch(legacy);
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-conflict-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-packed-conflict-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-ofs-conflict-open")).toBeEnabled();
  expect(actions()).toEqual([]);
});

it("requires its explicit fixture capability and localized independently bounded consent", async () => {
  await open(ref);
  expect(screen.queryByTestId("fleet-conflict-open")).toBeNull();
  expect(screen.queryByTestId("fleet-packed-conflict-open")).toBeNull();
  expect(screen.queryByTestId("fleet-ofs-conflict-open")).toBeNull();
  expect(screen.queryByTestId("fleet-stage-copy-open")).toBeNull();
  expect(id("dialog")).toHaveTextContent("Read-only REF-delta conflict review");
  await inspect();
  expect(id("source")).toHaveTextContent("T-146 · wt-d-06 · d-06");
  expect(id("source")).toHaveTextContent("Repository and checkout paths, branch, head and conflict object identities are not returned");
  for (const withheld of ["/disposable/source", "/disposable/trees", "taomni/attempt/", "b".repeat(40)]) {
    expect(id("dialog")).not.toHaveTextContent(withheld);
  }
  expect(id("source").querySelectorAll("bdi")).toHaveLength(0);
  expect(id("origin")).toHaveTextContent("loose, direct-packed and OFS-delta reviews cannot authorize it");
  expect(id("limits")).toHaveTextContent("256 closure members");
  expect(id("limits")).toHaveTextContent("OFS/REF mixing, thin packs, external bases, alternates and direct-only selection are unsupported");
  expect(id("consent").parentElement).toHaveTextContent("Return only numbered comparison results");
  expect(actions().map((a) => a.type)).toEqual(["inspect"]);
});

it("shares the exclusive review slot with both old modes, independently confirms and never offers a mutation", async () => {
  await open();
  for (const entry of ["checkout", "retained", "staging", "conflict", "packed-conflict", "ofs-conflict", "stage-copy"]) {
    expect(screen.getByTestId("fleet-" + entry + "-open")).toBeDisabled();
  }
  await compare();
  expect(id("report")).toBeVisible();
  expect(id("entries")).toHaveTextContent("1 · All three stages");
  expect(id("report")).toHaveTextContent("Names, object IDs and file contents are hidden");
  expect(id("preserve")).toHaveTextContent("records no resolution or permission to clean up");
  expect(query("consent")).toBeNull();
  expect(query("dialog-confirm")).toBeNull();
  expect(screen.queryByRole("button", { name: /^(Keep|Restore|Save|Remove|Resolve)/i })).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare"]);
  expect(actions()[1].confirmed).toBe(true);
  fireEvent.change(id("range"), { target: { value: "4" } });
  expect(id("entries")).toHaveTextContent("8");
  expect(actions()).toHaveLength(2);
  await click("dialog-cancel");
  expect(id("open")).toHaveFocus();
  expect(screen.getByTestId("fleet-packed-conflict-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-ofs-conflict-open")).toBeEnabled();
  await act(async () => fireEvent.click(screen.getByTestId("fleet-ofs-conflict-open")));
  expect(screen.getByTestId("fleet-ofs-conflict-inspect")).toBeDisabled();
  expect(screen.queryByTestId("fleet-ofs-conflict-consent")).toBeNull();
  expect(query("report")).toBeNull();
});

it("keeps a direct-packed original protected and rejects a cross-mode result without fallback", async () => {
  await open(all + "&refStorageChanged=1");
  select(5);
  await click("inspect");
  expect(id("block")).toHaveTextContent("No partial result or fallback");
  select(9);
  await click("inspect");
  expect(id("block")).toHaveTextContent("No partial result or fallback");
  expect(query("source")).toBeNull();
  expect(query("consent")).toBeNull();
  await compare();
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
  expect(invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_artifact_retirement"
    && ["retainedConflicts", "retainedPackedConflicts", "retainedPackedOfsConflicts"].includes(args.request.command.operation.type))).toHaveLength(0);
});

it("dismisses the original exact REF ticket on transient owner loss and independent capability revocation", async () => {
  await open();
  await inspect();
  await click("consent");
  const confirm = id("dialog-confirm");
  await act(async () => { transientArchivedOwnerLoss("settingsOpen"); confirm.click(); });
  expect(query("dialog")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "dismiss"]);
  expect(operations()[0].subscriptionId).toBe(operations()[1].subscriptionId);
  await click("open");
  await inspect();
  await click("consent");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "worktree.retainedPackedRefConflicts") }));
  expect(query("open")).toBeNull();
  expect(query("dialog")).toBeNull();
  expect(screen.getByTestId("fleet-packed-conflict-open")).toBeEnabled();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(0);
});

it("does not repaint a delayed redacted REF result after its owner disappears", async () => {
  await open();
  await inspect();
  await click("consent");
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return reply;
  });
  await click("dialog-confirm");
  await act(async () => { transientArchivedOwnerLoss("error"); finish(); });
  expect(query("dialog")).toBeNull();
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("expires the original approval and report and describes the independent scope in Chinese", async () => {
  setLocale("zh-CN");
  await open();
  expect(id("dialog")).toHaveTextContent("只读核对 REF 增量打包冲突");
  vi.useFakeTimers();
  await inspect();
  expect(id("consent").parentElement).toHaveTextContent("仅返回编号比对结果");
  await click("consent");
  await click("dialog-confirm");
  expect(id("report")).toBeVisible();
  act(() => vi.advanceTimersByTime(61000));
  expect(id("expired")).toBeVisible();
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
});

it("never sends an expired original consent and dismisses that exact ticket", async () => {
  await open(ref);
  vi.useFakeTimers();
  await inspect();
  const index = invoke.mock.calls.findIndex(([cmd, args]) => cmd === "orchestration_artifact_retirement"
    && args.request.command.operation.type === "retainedPackedRefConflicts"
    && args.request.command.operation.action.type === "inspect");
  const original = await invoke.mock.results[index].value;
  expect(original.status).toBe("inspection");
  await click("consent");
  act(() => vi.advanceTimersByTime(61000));
  expect(id("expired")).toBeVisible();
  expect(id("dialog-confirm")).toBeDisabled();
  expect(query("consent")).toBeNull();
  expect(query("source")).toBeNull();
  await click("dialog-confirm");
  expect(actions().map((action) => action.type)).toEqual(["inspect"]);
  await click("dialog-cancel");
  expect(query("dialog")).toBeNull();
  expect(actions()).toEqual([{ type: "inspect", worktreeId: "wt-d-06" }, { type: "dismiss", review: original.review }]);
  expect(operations()[1].subscriptionId).toBe(original.subscriptionId);
  expect(id("open")).toHaveFocus();
});
it("never restores an observed expired REF report when the wall clock rolls back", async () => {
  await open();
  vi.useFakeTimers();
  await compare();
  const original = Date.now();
  expect(id("report")).toBeVisible();
  act(() => vi.advanceTimersByTime(61000));
  expect(id("expired")).toBeVisible();
  expect(query("report")).toBeNull();
  vi.setSystemTime(original + 1000);
  // Actual locale subscription rerender, no owner or scope change.
  act(() => setLocale("zh-CN"));
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
  expect(id("expired")).toBeVisible();
});

it("never restores an observed expired REF consent after wall clock rollback", async () => {
  await open();
  vi.useFakeTimers();
  await inspect();
  await click("consent");
  const original = Date.now();
  act(() => vi.advanceTimersByTime(61000));
  expect(id("expired")).toBeVisible();
  expect(id("dialog-confirm")).toBeDisabled();
  vi.setSystemTime(original + 1000);
  act(() => setLocale("zh-CN"));
  expect(id("dialog-confirm")).toBeDisabled();
  expect(query("source")).toBeNull();
  expect(query("consent")).toBeNull();
});

it("retires REF consent synchronously on a wall regression and permits only a fresh independent inspection", async () => {
  await open();
  vi.useFakeTimers();
  await inspect();
  await click("consent");
  const original = Date.now();
  const stale = id("dialog-confirm");
  vi.setSystemTime(original - 1000);
  await act(async () => { stale.click(); });
  expect(actions().map((action) => action.type)).toEqual(["inspect"]);
  expect(id("expired")).toBeVisible();
  expect(query("source")).toBeNull();
  vi.setSystemTime(original);
  act(() => setLocale("zh-CN"));
  expect(id("expired")).toBeVisible();
  expect(id("dialog-confirm")).toBeDisabled();
  await click("dialog-cancel");
  expect(actions().map((action) => action.type)).toEqual(["inspect", "dismiss"]);
  await click("open");
  await inspect();
  await click("consent");
  await click("dialog-confirm");
  expect(id("report")).toBeVisible();
});

it("does not repaint a delayed REF report after monotonic expiry and wall rollback", async () => {
  await open();
  vi.useFakeTimers();
  await inspect();
  await click("consent");
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return reply;
  });
  const original = Date.now();
  await click("dialog-confirm");
  act(() => vi.advanceTimersByTime(61000));
  expect(id("expired")).toBeVisible();
  vi.setSystemTime(original + 1000);
  await act(async () => {
    setLocale("zh-CN");
    finish();
  });
  expect(actions().map((action) => action.type)).toEqual(["inspect", "compare"]);
  expect(id("expired")).toBeVisible();
  expect(query("source")).toBeNull();
  expect(query("report")).toBeNull();
});

it("never paints a REF inspection if the reply injects a withheld path or object identity", async () => {
  await open(ref);
  select(6);
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    return { ...reply, repoRoot: "/withheld", head: "f".repeat(40) };
  });
  await click("inspect");
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("dialog")).toBeNull();
  expect(query("source")).toBeNull();
  expect(query("consent")).toBeNull();
  expect(screen.queryByText("/withheld")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect"]);
});
