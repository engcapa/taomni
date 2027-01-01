import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1";
const url = location.href;
const locale = getLocale();
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation);
const actions = () => commands().filter((op) => op.type === "stageRecovery").map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-stage-copy-" + key);
const query = (key: string) => screen.queryByTestId("fleet-stage-copy-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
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
  window.history.replaceState({}, "", url);
});

async function launch(options = "&stageRecovery=1") {
  window.history.replaceState({}, "", fixture + options);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}

async function open() {
  id("open").focus();
  await click("open");
  expect(id("cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
  expect(id("limits")).toHaveTextContent("8 KiB");
  expect(screen.getByTestId("fleet-staging-open")).toBeDisabled();
  expect(screen.getByTestId("fleet-checkout-open")).toBeDisabled();
}

async function select(n: number) {
  fireEvent.change(id("choice"), { target: { value: "wt-d-0" + n } });
  expect(id("inspect")).toBeEnabled();
  await click("inspect");
}

async function offer(n: number) {
  await select(n);
  expect(id("source")).toHaveTextContent("Task T-" + (140 + n));
  expect(id("read")).not.toBeChecked();
  expect(id("review")).toBeDisabled();
  expect(query("text")).toBeNull();
  expect(id("cancel")).toHaveFocus();
}

async function preview(n = 5) {
  await offer(n);
  await click("read");
  await click("review");
  expect(id("text")).toHaveTextContent("Public paragraph in the staged version.");
  expect(id("text")).toHaveTextContent("Preserve the separate draft.");
  expect(id("text").querySelector("a")).toBeNull();
  expect(id("proposal")).toHaveTextContent("recovered-stage-");
  expect(id("cancel")).toHaveFocus();
  expect(id("public")).not.toBeChecked();
  expect(id("private")).not.toBeChecked();
  expect(id("save")).toBeDisabled();
}

async function approve() {
  await click("public");
  expect(id("save")).toBeDisabled();
  await click("private");
  expect(id("save")).toBeEnabled();
  await click("save");
}

it("creates only a separate private copy after both declarations and verifies its original identity on reopen", async () => {
  await launch();
  await open();
  expect(id("boundary")).toHaveTextContent("quarantine");
  await preview();
  expect(id("source")).toHaveTextContent("Git index v4 · Entry 1");
  expect(id("outcome")).toHaveTextContent("differs from the current file");
  const destination = id("proposal").textContent;
  await approve();
  expect(id("receipt")).toHaveTextContent("Saved and verified");
  expect(id("receipt")).toHaveTextContent("still quarantined");
  expect(id("location").textContent).toBe(destination);
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  await click("cancel");
  expect(id("open")).toHaveFocus();
  await open();
  await offer(5);
  expect(id("existing")).toHaveTextContent("cannot create a second copy");
  await click("read");
  await click("review");
  expect(id("opened")).toHaveTextContent("No new file was created");
  expect(id("text")).toHaveTextContent("Public paragraph");
  expect(id("location").textContent).toBe(destination);
  expect(query("save")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "review", "save", "inspect", "review"]);
  const written = actions()[2];
  expect(Object.keys(written).sort()).toEqual([
    "acknowledgePrivateCopy", "acknowledgePublic", "confirmed", "operationId", "position", "review", "type", "worktreeId",
  ]);
  expect(destination).toContain(written.operationId);
  expect(JSON.stringify(commands())).not.toContain("Public paragraph");
  expect(JSON.stringify(commands())).not.toContain("public.txt");
});

it("discards all copy approvals when changing the selected protected checkout or comparison method", async () => {
  await launch("&stageRecovery=1&retainedIndexV4=1");
  await open();
  expect(screen.getByTestId("fleet-index-v4-open")).toBeDisabled();
  await preview(7);
  expect(id("source")).toHaveTextContent("Git index v3 · Entry 2");
  expect(id("outcome")).toHaveTextContent("has no working file");
  await click("private");
  await click("back");
  expect(id("choice")).toHaveValue("");
  expect(query("text")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  await preview(8);
  expect(id("source")).toHaveTextContent("Git index v2 · Entry 1");
  await click("cancel");
  expect(screen.getByTestId("fleet-index-v4-open")).toBeEnabled();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "review", "dismiss", "inspect", "review", "dismiss"]);
});

it("keeps old checkouts protected and clears the selection when moving to an empty page", async () => {
  await launch();
  await open();
  await select(3);
  expect(id("alert")).toHaveTextContent("Older index observations alone");
  expect(query("review")).toBeNull();
  await click("cancel");
  await open();
  await click("next");
  expect(query("next")).toBeNull();
  expect(id("empty")).toHaveTextContent("No protected checkout");
  expect(id("inspect")).toBeDisabled();
  expect(commands().at(-1)).toEqual({ type: "list", after: "wt-d-10" });
  expect(actions()).toHaveLength(1);
});

it("treats a lost save receipt as an unknown effect and uses a fresh personal review without replay", async () => {
  await launch("&stageRecovery=1&stageLost=1");
  await open();
  await preview();
  const location = id("proposal").textContent;
  await approve();
  expect(id("alert")).toHaveTextContent("Result unknown");
  expect(id("location").textContent).toBe(location);
  expect(query("text")).toBeNull();
  expect(query("receipt")).toBeNull();
  expect(query("save")).toBeNull();
  await click("cancel");
  await open();
  await offer(5);
  await click("read");
  await click("review");
  expect(id("opened")).toHaveTextContent("recorded private copy");
  expect(actions().filter((a) => a.type === "save")).toHaveLength(1);
});

it("never reads a possibly absent pending output or retries an incomplete authorization", async () => {
  await launch("&stageRecovery=1&stagePending=1");
  await open();
  await select(5);
  expect(id("alert")).toHaveTextContent("absent or incomplete");
  expect(id("location")).toHaveTextContent("recovered-stage-");
  expect(query("read")).toBeNull();
  expect(query("inspect")).toBeNull();
  expect(query("text")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect"]);
});

it("drops the one-off decision when the Vault epoch, subscription or capability changes", async () => {
  await launch();
  await open();
  await preview();
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  expect(query("modal")).toBeNull();
  await open();
  await preview();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(query("text")).toBeNull();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "worktree.stageRecovery") }));
  expect(query("open")).toBeNull();
  expect(actions().every((a) => a.type !== "save")).toBe(true);
});

it("does not widen the existing index review permission or offer recovery by default", async () => {
  await launch("&retainedIndexV3=1&retainedIndexV4=1");
  expect(screen.getByTestId("fleet-index-v4-open")).toBeEnabled();
  expect(query("open")).toBeNull();
  expect(actions()).toEqual([]);
});

it("reports stale evidence in both languages without rendering a body or a write button", async () => {
  await launch("&stageRecovery=1&stageChanged=1");
  await open();
  await offer(5);
  await click("read");
  await click("review");
  expect(id("alert")).toHaveTextContent("Could not verify");
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(id("alert")).toHaveTextContent("无法核实工作树");
  expect(id("boundary")).toHaveTextContent("只新建一份独立的私有副本");
  expect(id("limits")).toHaveTextContent("隐藏原路径");
});

it("clears a timed out approval and hides the staged body", async () => {
  await launch();
  vi.useFakeTimers();
  await open();
  await preview();
  await click("private");
  await act(async () => { vi.advanceTimersByTime(60_005); });
  expect(id("alert")).toHaveTextContent("review expired");
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
});

it("withdraws the right ticket when an in-flight read returns after cancellation", async () => {
  await launch();
  await open();
  await offer(5);
  await click("read");
  let answer: (() => void) | undefined;
  invoke.mockImplementationOnce((cmd, args) => {
    const result = invokeOrchestration(cmd, args);
    return new Promise((resolve) => { answer = () => resolve(result); });
  });
  await click("review");
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  expect(query("modal")).toBeNull();
  await act(async () => { answer!(); });
  expect(query("text")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().every((a) => a.type !== "save")).toBe(true);
});

it("releases the shared owner slot on an unavailable inventory", async () => {
  await launch("&stageRecovery=1&stageInventoryFailed=1");
  await click("open");
  expect(id("error")).toHaveTextContent("Could not verify");
  expect(id("open")).toBeEnabled();
  expect(screen.getByTestId("fleet-staging-open")).toBeEnabled();
  expect(query("modal")).toBeNull();
  expect(actions()).toHaveLength(0);
});

it.each(["focus", "timer", "save"])("R2468 drops approved text on rollback detected by %s and requires a new reading", async (event) => {
  await launch();
  vi.useFakeTimers();
  const started = Date.now();
  await open();
  await preview();
  await click("public");
  await click("private");
  expect(id("save")).toBeEnabled();
  vi.setSystemTime(started - 10000);
  if (event === "focus") act(() => { window.dispatchEvent(new Event("focus")); });
  else if (event === "timer") act(() => { vi.advanceTimersByTime(1100); });
  else await click("save");
  expect(id("alert")).toHaveTextContent("review expired");
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  expect(query("recheck")).toBeNull();
  expect(query("location")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "review", "dismiss"]);
  vi.setSystemTime(started);
  await click("cancel");
  expect(id("open")).toHaveFocus();
  await open();
  await offer(5);
  expect(query("existing")).toBeNull();
  expect(id("read")).not.toBeChecked();
  expect(actions().at(-1).type).toBe("inspect");
});

it("R2468 keeps a valid save receipt when delivery crosses the original deadline", async () => {
  await launch();
  vi.useFakeTimers();
  await open();
  await preview();
  let finish!: () => void;
  const pause = new Promise<void>((resolve) => { finish = resolve; });
  await click("public");
  await click("private");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await pause;
    return reply;
  });
  await click("save");
  await act(async () => { vi.advanceTimersByTime(60001); });
  expect(query("text")).toBeNull();
  expect(id("cancel")).toBeDisabled();
  await act(async () => { finish(); await pause; });
  expect(id("receipt")).toHaveTextContent("Saved and verified");
  expect(actions().map((a) => a.type)).toEqual(["inspect", "review", "save"]);
});
