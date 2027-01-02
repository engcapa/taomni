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
const both = "&retainedPackedConflicts=1&retainedConflicts=1&stageRecovery=1&conflictRecovery=1";
const url = location.href;
const locale = getLocale();
const actions = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_artifact_retirement"
  && args.request.command.operation.type === "retainedPackedConflicts").map(([, args]) => args.request.command.operation.action);
const id = (key: string) => screen.getByTestId("fleet-packed-conflict-" + key);
const query = (key: string) => screen.queryByTestId("fleet-packed-conflict-" + key);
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

async function launch(flags = both) {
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
async function inspect(n = 5) {
  select(n);
  await click("inspect");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("dialog-confirm")).toBeDisabled();
  expect(query("report")).toBeNull();
}
async function compare(n = 5) {
  await inspect(n);
  await click("consent");
  await click("dialog-confirm");
}

it("never derives the packed reader from loose, staging or side recovery capabilities", async () => {
  await launch("&retainedConflicts=1&stageRecovery=1&conflictRecovery=1");
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-conflict-open")).toBeEnabled();
  expect(actions()).toEqual([]);
});

it("uses the independently advertised packed-only capability, without enabling a loose or recovery mode", async () => {
  await open("&retainedPackedConflicts=1");
  expect(screen.queryByTestId("fleet-conflict-open")).toBeNull();
  expect(screen.queryByTestId("fleet-stage-copy-open")).toBeNull();
  expect(id("dialog")).toHaveTextContent("Read-only packed conflict review");
  await inspect();
  expect(id("origin")).toHaveTextContent("separate approval is required");
  expect(id("limits")).toHaveTextContent("4,096 direct objects");
  expect(id("consent").parentElement).toHaveTextContent("Return only a numbered comparison");
});

it("requires independent consent, shares one review slot and returns only numbered read-only results", async () => {
  await open();
  for (const entry of ["checkout", "retained", "staging", "conflict", "stage-copy"]) {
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
  expect(actions().map((v) => v.type)).toEqual(["inspect", "compare"]);
  expect(actions()[1].confirmed).toBe(true);
  fireEvent.change(id("range"), { target: { value: "4" } });
  expect(id("entries")).toHaveTextContent("8");
  expect(actions()).toHaveLength(2);
  await click("dialog-cancel");
  expect(id("open")).toHaveFocus();
  expect(screen.getByTestId("fleet-conflict-open")).toBeEnabled();
  await act(async () => fireEvent.click(screen.getByTestId("fleet-conflict-open")));
  expect(screen.getByTestId("fleet-conflict-inspect")).toBeDisabled();
  expect(screen.queryByTestId("fleet-conflict-consent")).toBeNull();
  expect(query("report")).toBeNull();
});

it("keeps a separately captured loose original protected, never falls back, and fails closed on a changed storage report", async () => {
  await open(both + "&packedStorageChanged=1");
  select(9);
  await click("inspect");
  expect(id("block")).toHaveTextContent("An unresolved flag alone is insufficient");
  expect(query("source")).toBeNull();
  expect(query("consent")).toBeNull();
  await compare();
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().filter((v) => v.type === "compare")).toHaveLength(1);
});

it("retires the exact packed approval when owner capability is lost, including transient interruption", async () => {
  await open();
  await inspect();
  await click("consent");
  const confirm = id("dialog-confirm");
  await act(async () => { transientArchivedOwnerLoss("settingsOpen"); confirm.click(); });
  expect(query("dialog")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().map((v) => v.type)).toEqual(["inspect", "dismiss"]);
  await click("open");
  await inspect();
  await click("consent");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "worktree.retainedPackedConflicts") }));
  expect(query("open")).toBeNull();
  expect(query("dialog")).toBeNull();
  expect(screen.getByTestId("fleet-conflict-open")).toBeEnabled();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().filter((v) => v.type === "compare")).toHaveLength(0);
});

it("discards delayed packed comparison output after owner loss and never returns a stale projection", async () => {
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
  expect(actions().filter((v) => v.type === "compare")).toHaveLength(1);
});

it("expires the redacted result and accurately describes the separate consent in Chinese", async () => {
  setLocale("zh-CN");
  await open();
  expect(id("dialog")).toHaveTextContent("只读核对打包冲突");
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
