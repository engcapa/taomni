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
const calls = () => commands().filter((op) => op.type === "conflictRecovery");
const saves = () => calls().filter((op) => op.action.type === "save");
const enabled = "&stageRecovery=1&retainedConflicts=1&conflictRecovery=1";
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

async function launch(options = enabled) {
  window.history.replaceState({}, "", fixture + options);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}

async function open() {
  expect(id("open")).toHaveTextContent("or a conflict version");
  id("open").focus();
  await click("open");
  expect(id("modal")).toBeVisible();
  expect(id("cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
  expect(id("version")).toHaveValue("ordinary");
  expect(screen.getByTestId("fleet-conflict-open")).toBeDisabled();
}
function version(side: string) {
  fireEvent.change(id("version"), { target: { value: side } });
}
function choose(n: number) {
  fireEvent.change(id("choice"), { target: { value: "wt-d-" + String(n).padStart(2, "0") } });
}
async function inspect(side: string, n = 5) {
  version(side);
  expect(id("choice")).toHaveValue("");
  expect(id("inspect")).toBeDisabled();
  choose(n);
  expect(id("inspect")).toBeEnabled();
  await click("inspect");
}
async function preview(side: string, n = 5) {
  await inspect(side, n);
  expect(id("read")).not.toBeChecked();
  expect(query("text")).toBeNull();
  expect(id("review")).toBeDisabled();
  await click("read");
  await click("review");
  expect(id("text").querySelector("a")).toBeNull();
  expect(id("cancel")).toHaveFocus();
  expect(id("public")).not.toBeChecked();
  expect(id("private")).not.toBeChecked();
  expect(id("save")).toBeDisabled();
}
async function save() {
  await click("public");
  expect(id("save")).toBeDisabled();
  await click("private");
  expect(id("save")).toBeEnabled();
  await click("save");
}

it("requires both independent conflict capabilities and retains the ordinary recovery route", async () => {
  await launch("&stageRecovery=1&retainedConflicts=1");
  await click("open");
  expect(query("version")).toBeNull();
  choose(5);
  await click("inspect");
  expect(id("source")).toHaveTextContent("Entry 1");
  expect(calls()).toHaveLength(0);
  expect(commands().at(-1).type).toBe("stageRecovery");
  await click("cancel");
  expect(id("open")).toHaveFocus();
});

it("selects only a named index side and clears the protected checkout on every change", async () => {
  await launch();
  await open();
  expect(query("selected")).toBeNull();
  choose(5);
  expect(id("inspect")).toBeEnabled();
  version("ours");
  expect(id("choice")).toHaveValue("");
  expect(id("inspect")).toBeDisabled();
  expect(id("limits")).toHaveTextContent("8 KiB");
  expect(id("selected")).toHaveTextContent("Current side (ours, stage 2)");
  expect(id("disclosure")).toHaveTextContent("do not prove who wrote the text");
  choose(5);
  version("base");
  expect(id("selected")).toHaveTextContent("Base (stage 1)");
  expect(id("inspect")).toBeDisabled();
  version("ordinary");
  expect(query("selected")).toBeNull();
  expect(calls()).toHaveLength(0);
  await click("cancel");
  expect(id("open")).toHaveFocus();
});

it("binds read, public text approval, new private destination and reopening separately for all three stages", async () => {
  await launch();
  const locations = new Set<string>();
  for (const [side, text] of [
    ["base", "original base version"], ["ours", "current side of the index"], ["theirs", "incoming side of the index"],
  ]) {
    await open();
    await preview(side);
    expect(id("source")).toHaveTextContent("Git index v4 · Entry 1");
    expect(id("outcome")).toHaveTextContent("differs from the current file");
    expect(id("text")).toHaveTextContent(text);
    expect(id("proposal")).toHaveTextContent("recovered-stage-");
    const output = id("proposal").textContent!;
    expect(locations.has(output)).toBe(false);
    locations.add(output);
    await save();
    expect(saves().at(-1).side).toBe(side);
    expect(id("receipt")).toHaveTextContent("still quarantined");
    expect(id("location").textContent).toBe(output);
    expect(query("text")).toBeNull();
    expect(query("save")).toBeNull();
    await click("cancel");
    await open();
    await inspect(side);
    expect(id("existing")).toHaveTextContent("cannot create a second copy");
    expect(id("review")).toBeDisabled();
    await click("read");
    await click("review");
    expect(id("opened")).toHaveTextContent("No new file was created");
    expect(id("text")).toHaveTextContent(text);
    expect(id("location").textContent).toBe(output);
    expect(query("save")).toBeNull();
    await click("cancel");
  }
  expect(saves()).toHaveLength(3);
  expect(locations.size).toBe(3);
  expect(JSON.stringify(calls())).not.toMatch(/paragraph|public\.txt|checkout|\.git|destination|objectId/);
});

it("refuses a deleted side and never substitutes its surviving peer or a missing base on the next page", async () => {
  await launch();
  await open();
  await inspect("ours", 9);
  expect(id("alert")).toHaveTextContent("This side may be missing");
  expect(query("review")).toBeNull();
  expect(query("save")).toBeNull();
  await click("cancel");
  await open();
  await preview("theirs", 9);
  expect(id("source")).toHaveTextContent("Git index v3 · Entry 3");
  expect(id("outcome")).toHaveTextContent("has no working file");
  await click("cancel");
  await open();
  await click("next");
  await inspect("base", 11);
  expect(id("alert")).toHaveTextContent("A comparison alone cannot authorize recovery");
  expect(query("text")).toBeNull();
  await click("cancel");
  await open();
  await click("next");
  await preview("ours", 11);
  expect(id("source")).toHaveTextContent("Git index v2 · Entry 2");
  expect(saves()).toHaveLength(0);
});

it("never carries over a public declaration, previous read or canceled side into another selection", async () => {
  await launch();
  await open();
  await preview("base");
  await click("public");
  await click("back");
  expect(query("text")).toBeNull();
  expect(id("version")).toHaveValue("ordinary");
  expect(id("choice")).toHaveValue("");
  expect(calls().at(-1)).toMatchObject({ side: "base", action: { type: "dismiss" } });
  await preview("ours");
  await click("private");
  await click("cancel");
  expect(query("text")).toBeNull();
  expect(id("open")).toHaveFocus();
  expect(calls().at(-1)).toMatchObject({ side: "ours", action: { type: "dismiss" } });
  expect(saves()).toHaveLength(0);
});

it("requires fresh evidence and verification after a lost private copy result without ever retrying", async () => {
  await launch(enabled + "&stageLost=1");
  await open();
  await preview("theirs");
  const location = id("proposal").textContent;
  await save();
  expect(id("alert")).toHaveTextContent("Result unknown");
  expect(id("location").textContent).toBe(location);
  expect(query("receipt")).toBeNull();
  expect(query("text")).toBeNull();
  await click("cancel");
  await open();
  await inspect("theirs");
  expect(id("existing")).toHaveTextContent("already recorded");
  await click("read");
  await click("review");
  expect(id("location").textContent).toBe(location);
  expect(query("save")).toBeNull();
  expect(saves()).toHaveLength(1);
});

it("shows uncertain reservation and a separate owner action without reading content after interruption", async () => {
  await launch(enabled + "&stagePending=1");
  await open();
  await inspect("ours");
  expect(id("alert")).toHaveTextContent("absent or incomplete");
  expect(id("location")).toHaveTextContent("public.txt");
  expect(query("review")).toBeNull();
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  expect(calls().map((entry) => entry.action.type)).toEqual(["inspect"]);
});

it("honors the original expiry and current subscription and never grants a new copy on lock", async () => {
  await launch();
  vi.useFakeTimers();
  await open();
  await preview("ours");
  await click("private");
  await act(async () => { vi.advanceTimersByTime(60_005); });
  expect(id("alert")).toHaveTextContent("review expired");
  expect(query("text")).toBeNull();
  expect(calls().at(-1)).toMatchObject({ side: "ours", action: { type: "dismiss" } });
  await click("cancel");
  await open();
  await preview("theirs");
  const original = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("modal")).toBeNull();
  expect(calls().at(-1)).toMatchObject({ side: "theirs", subscriptionId: original, action: { type: "dismiss" } });
  await open();
  await preview("base");
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  expect(query("modal")).toBeNull();
  expect(calls().at(-1)).toMatchObject({ side: "base", subscriptionId: "replacement", action: { type: "dismiss" } });
  expect(saves()).toHaveLength(0);
});

it("withdraws a late read in its original side after the authority is removed", async () => {
  await launch();
  await open();
  await inspect("theirs");
  await click("read");
  let answer: (() => void) | undefined;
  invoke.mockImplementationOnce((cmd, args) => {
    const response = invokeOrchestration(cmd, args);
    return new Promise((resolve) => { answer = () => resolve(response); });
  });
  await click("review");
  expect(id("cancel")).toBeEnabled();
  expect(id("review")).toBeDisabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((s) => s !== "worktree.conflictRecovery") }));
  await act(async () => { answer!(); });
  expect(query("modal")).toBeNull();
  expect(query("text")).toBeNull();
  const last = calls().at(-1);
  expect(last.side).toBe("theirs");
  expect(last.action.type).toBe("dismiss");
  expect(saves()).toHaveLength(0);
});

it("shows bilingual side-specific limits and clears disputed source text without a save control", async () => {
  await launch(enabled + "&stageChanged=1");
  await open();
  await inspect("base");
  expect(id("selected")).toHaveTextContent("Base (stage 1)");
  act(() => setLocale("zh-CN"));
  expect(id("selected")).toHaveTextContent("共同基线");
  expect(id("disclosure")).toHaveTextContent("不能补造缺失的版本");
  expect(id("limits")).toHaveTextContent("所有冲突对象");
  await click("read");
  await click("review");
  expect(id("alert")).toHaveTextContent("无法核实工作树");
  expect(query("text")).toBeNull();
  expect(query("save")).toBeNull();
  expect(saves()).toHaveLength(0);
});
