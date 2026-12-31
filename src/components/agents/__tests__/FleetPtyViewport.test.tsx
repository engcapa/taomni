import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readPtyPresets, validFrame, type PtyFrame } from "../../../lib/orchestration/ptyReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { ptyFixture, ptyMultiple } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const request = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const preset = { ...ptyMultiple, viewport: true as const };
const target = { ...request, preset };
const prompt = "Explain this public sample";
const propose = { review: "c".repeat(64), prompt };
const actions = () => invoke.mock.calls.filter(([c]) => c === "orchestration_pty_review");
const control = (id: string) => screen.getByTestId("fleet-pty-" + id);
const query = (id: string) => screen.queryByTestId("fleet-pty-" + id);
const read = () => act(async () => { fireEvent.click(control("read")); });
const current = () => ptyFixture({ request }, request.generation) as PtyFrame;
const proposal = () => ptyFixture({ request: { ...request, propose } }, request.generation) as PtyFrame;

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow&viewport=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-pty-read");
  expect(query("screen")).toBeNull();
  expect(actions()).toHaveLength(0);
}

it("offers the exact current view first and keeps the overwritten tail out of the decision path", async () => {
  await open();
  await read();
  expect(control("position")).toHaveTextContent("Alternate screen snapshot · Cursor at row 4, column 2");
  const view = control("screen");
  expect(view).toHaveAttribute("tabindex", "0");
  expect(view.textContent?.split("\n")).toEqual(current().viewport!.rows);
  expect(query("tail")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("Public result");
  fireEvent.change(control("follow"), { target: { value: prompt } });
  control("history").focus();
  fireEvent.click(control("history"));
  expect(control("history")).toHaveFocus();
  expect(control("tail")).toHaveTextContent("First answer ready for review");
  expect(query("screen")).toBeNull();
  expect(control("follow")).not.toBeVisible();
  fireEvent.click(control("preview"));
  expect(actions()).toHaveLength(1);
  fireEvent.click(control("history"));
  expect(control("follow")).toHaveValue(prompt);
  fireEvent.keyDown(control("follow"), { key: "Enter" });
  await screen.findByTestId("fleet-pty-send");
  expect(actions()).toHaveLength(2);
  fireEvent.click(control("history"));
  expect(control("send")).not.toBeVisible();
  fireEvent.click(control("send"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(control("history"));
  fireEvent.click(control("send"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(prompt);
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("review")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 9 }));
  expect(query("screen")).toBeNull();
  expect(actions().some(([, args]) => args.request.answer)).toBe(false);
});

it("rejects missing, malformed, blank or changed screens even when the log and byte count match", () => {
  const previous = current();
  const grid = previous.viewport!;
  expect(readPtyPresets([preset])).toEqual([preset]);
  expect(readPtyPresets([{ ...preset, viewport: false }])).toEqual([]);
  expect(readPtyPresets([{ ...preset, raw: "forbidden" }])).toEqual([]);
  expect(validFrame(previous, target)).toBe(true);
  expect(validFrame(previous, { ...target, preset: ptyMultiple })).toBe(false);
  expect(validFrame({ ...previous, viewport: undefined }, target)).toBe(false);
  expect(validFrame({ ...previous, viewport: { ...grid, rows: Array(32).fill("") }, canPropose: false }, target)).toBe(true);
  for (const change of [
    { rows: grid.rows.slice(0, 31) }, { rows: Array(32).fill("") }, { rows: Array(32).fill(3) },
    { rows: Array(32).fill("A".repeat(121)) }, { rows: Array(32).fill("\u202econtrol") },
    { rows: Array(32).fill("line\nbreak") }, { rows: Array(32).fill("\x1b]52;") },
    { rows: Array(32).fill("sk-proj-private") }, { rows: Array(32).fill("\ud800") },
    { rows: Array(32).fill("测".repeat(400)) }, { rows: Array(32).fill("测".repeat(1025)) },
    { cursorRow: 0 }, { cursorRow: 33 }, { cursorColumn: 1.2 }, { cursorColumn: 121 },
    { columns: 100 }, { cursorVisible: 1 }, { alternate: null }, { raw: "forbidden" },
  ]) {
    expect(validFrame({ ...previous, viewport: { ...grid, ...change } } as PtyFrame, target)).toBe(false);
  }
  const next = proposal();
  expect(validFrame(next, target, { previous, prompt })).toBe(true);
  for (const change of [
    { rows: [...grid.rows].reverse() }, { cursorRow: 1 }, { cursorColumn: 120 },
    { alternate: false }, { cursorVisible: false },
  ]) expect(validFrame({ ...next, viewport: { ...grid, ...change } }, target, { previous, prompt })).toBe(false);
});

it("requires a fresh review after returning to the dispatch and ignores late views from the old one", async () => {
  await open();
  let complete!: (value: PtyFrame) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  fireEvent.click(control("read"));
  expect(control("read")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  expect(query("review")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  await act(async () => { complete(current()); });
  expect(query("screen")).toBeNull();
  const frame = current();
  frame.viewport!.alternate = false;
  frame.viewport!.cursorVisible = false;
  frame.viewport!.rows[1] = "  <em>新画面</em>";
  invoke.mockResolvedValueOnce(frame);
  act(() => setLocale("zh-CN"));
  await read();
  expect(control("position")).toHaveTextContent("主屏快照 · 光标已隐藏");
  expect(control("screen")).toHaveTextContent("<em>新画面</em>");
  expect(control("screen").querySelector("em")).toBeNull();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(query("review")).toBeNull();
  expect(actions()).toHaveLength(2);
});

it("drops expired content while inspecting the log and withdraws stale proposal consent", async () => {
  await open();
  await read();
  fireEvent.change(control("follow"), { target: { value: prompt } });
  const wrong = proposal();
  wrong.viewport!.cursorRow++;
  invoke.mockResolvedValueOnce(wrong);
  await act(async () => { fireEvent.click(control("preview")); });
  expect(query("send")).toBeNull();
  expect(control("status")).toHaveTextContent("could not be verified");
  expect(query("screen")).toBeNull();
  vi.useFakeTimers();
  await read();
  fireEvent.click(control("history"));
  expect(control("tail")).toBeVisible();
  await act(async () => { await vi.advanceTimersByTimeAsync(60_002); });
  expect(query("tail")).toBeNull();
  expect(query("history")).toBeNull();
  expect(control("status")).toHaveTextContent("snapshot expired");
  expect(actions().some(([, args]) => args.request.answer)).toBe(false);
});
