import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { validCapturePage, validCaptureQuery, type CapturePage } from "../../../lib/orchestration/ptyCapture";
import { readPtyPresets, type PtyFrame } from "../../../lib/orchestration/ptyReview";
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
const preset = { ...ptyMultiple, viewport: true as const, captureBytes: 65536 as const };
const target = { ...request, preset };
const actions = () => invoke.mock.calls.filter(([c]) => c === "orchestration_pty_review").map(([, p]) => p.request);
const control = (id: string) => screen.getByTestId("fleet-pty-" + id);
const absent = (id: string) => expect(screen.queryByTestId("fleet-pty-" + id)).toBeNull();
const find = (id: string) => screen.findByTestId("fleet-pty-" + id);
const click = (id: string) => fireEvent.click(control(id));

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow&viewport=1&capture=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
});

async function session() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await find("read"));
  await find("screen");
}

async function open() {
  await session();
  fireEvent.change(control("follow"), { target: { value: "Unsaved message" } });
  click("capture-open");
  expect(control("capture-query")).toHaveFocus();
  for (const id of ["review", "screen", "follow", "send", "accept", "fail"]) absent(id);
}

it("does not collect or offer larger history for an unmodified terminal", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow&viewport=1");
  await session();
  absent("capture-open");
  expect(control("follow")).toBeVisible();
  expect(readPtyPresets([preset])).toEqual([preset]);
  for (const captureBytes of [null, false, true, 0, 1, 65535, 65537, "65536"]) {
    expect(readPtyPresets([{ ...preset, captureBytes }])).toEqual([]);
  }
  expect(readPtyPresets([{ ...ptyMultiple, captureBytes: 65536 }])).toEqual([]);
});

it("pages through one filtered copy, revokes the cursor and requires a fresh frame", async () => {
  await open();
  click("capture-read");
  expect(await find("capture-text")).toHaveTextContent("Public example two");
  expect(control("capture-text")).toHaveFocus();
  expect(control("capture-newer")).toBeDisabled();
  expect(control("capture-range")).toHaveTextContent("Page 3 of 3");
  expect(control("capture-range")).toHaveTextContent("8193");
  click("capture-older");
  expect(await find("capture-text")).toHaveTextContent("Only the middle page");
  expect(control("capture-range")).toHaveTextContent("4097–8192");
  click("capture-older");
  expect(await find("capture-text")).toHaveTextContent("Public example <b>one</b>");
  expect(control("capture-text").querySelector("b")).toBeNull();
  expect(control("capture-older")).toBeDisabled();
  click("capture-newer");
  expect(await find("capture-text")).toHaveTextContent("Only the middle page");
  fireEvent.keyDown(control("capture-text"), { key: "Escape", keyCode: 229 });
  expect(control("capture-text")).toBeVisible();
  fireEvent.keyDown(control("capture-text"), { key: "Escape" });
  expect(control("read")).toHaveFocus();
  absent("screen");
  absent("follow");
  expect(actions().map((r) => r.capture?.kind)).toEqual([undefined, "open", "older", "older", "newer", "close"]);
  expect(actions().every((r) => !r.answer && !r.propose)).toBe(true);
  expect(new Set(actions().slice(2).map((r) => r.capture.cursor)).size).toBe(4);
  expect(JSON.stringify(fleet.getState())).not.toContain("Old heading");
  click("read");
  expect(await find("follow")).toHaveValue("");
});

it("does not submit during composition, sends one literal query and skips nonmatching pages", async () => {
  await open();
  const box = control("capture-query");
  for (const value of ["no\n", "  test ", "password=notreal", "字".repeat(43), "a\u202eb", "\ud800"]) {
    expect(validCaptureQuery(value)).toBe(false);
  }
  expect(validCaptureQuery("🌍".repeat(32))).toBe(true);
  fireEvent.change(box, { target: { value: "字".repeat(43) } });
  expect(control("capture-invalid")).toHaveTextContent("128");
  expect(control("capture-read")).toBeDisabled();
  fireEvent.change(box, { target: { value: "Public example" } });
  for (const data of [{ keyCode: 229 }, { isComposing: true }, { repeat: true }, { ctrlKey: true }]) {
    fireEvent.keyDown(box, { key: "Enter", ...data });
  }
  expect(actions()).toHaveLength(1);
  fireEvent.keyDown(box, { key: "Enter" });
  const text = await find("capture-text");
  expect(text.querySelector("mark")?.textContent).toBe("Public example");
  expect(control("capture-info")).toHaveTextContent("· 2");
  expect(control("capture-range")).toHaveTextContent("Page 2 of 2");
  expect(actions()[1]).toEqual({ ...request, capture: { kind: "open", query: "Public example", review: "c".repeat(64) } });
  click("capture-older");
  expect(await find("capture-text")).toHaveTextContent("Old heading");
  expect(control("capture-range")).toHaveTextContent("Page 1 of 2");
  expect(actions()[2].capture).not.toHaveProperty("query");
  expect(actions()).toHaveLength(3);
});

it("returns an explicit empty page without retry or input", async () => {
  await open();
  fireEvent.change(control("capture-query"), { target: { value: "Public.*" } });
  click("capture-read");
  expect(await find("capture-empty")).toHaveTextContent("No matches");
  expect(control("capture-close")).toHaveFocus();
  absent("capture-text");
  absent("capture-older");
  absent("follow");
  expect(actions()).toHaveLength(2);
});

it("rejects wrong target, cursor, clock, counts, control text, extra fields and inconsistent pages", () => {
  const frame = ptyFixture({ request }, request.generation) as PtyFrame;
  const get = (capture: object) => ptyFixture({ request: { ...request, capture } }, request.generation) as CapturePage;
  const raw = get({ kind: "open", query: "", review: frame.review });
  expect(validCapturePage(raw, target, frame, "")).toBe(true);
  for (const changed of [
    { peerRef: "a".repeat(64) }, { generation: "foreign" }, { source: "f".repeat(64) }, { cursor: "not-id" },
    { expiresAtMs: raw.expiresAtMs + 1 }, { bytes: raw.bytes - 1 }, { retainedBytes: 65537 },
    { retainedBytes: raw.retainedBytes + 1 }, { truncated: true }, { startByte: 8193 }, { page: 2 }, { pages: 30 },
    { text: "\u001b]52;" }, { text: "api_key=example" }, { text: "界".repeat(1400) },
    { matches: 1 }, { pageMatches: 1 }, { answer: true },
  ]) expect(validCapturePage({ ...raw, ...changed }, target, frame, "")).toBe(false);
  const prior = get({ kind: "older", cursor: raw.cursor });
  const move = { direction: "older" as const, previous: raw };
  expect(validCapturePage(prior, target, frame, "", move)).toBe(true);
  for (const changed of [{ source: frame.review }, { cursor: raw.cursor }, { page: 1 }, { startByte: 4095 },
    { pages: 2 }, { text: "" }, { matches: 1 }]) {
    expect(validCapturePage({ ...prior, ...changed }, target, frame, "", move)).toBe(false);
  }
});

it("rejects an unverified page and returns focus without revealing the old approval", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow&viewport=1&capture=bad");
  await open();
  click("capture-read");
  expect(await find("capture-error")).toHaveTextContent("could not be verified");
  absent("capture-text");
  absent("preview");
  click("capture-close");
  expect(control("read")).toHaveFocus();
  absent("follow");
  expect(actions()).toHaveLength(2);
});

it.each(["hidden", "permission", "vault", "cancel"])("drops the view on %s and ignores a late page", async (cause) => {
  await open();
  let release!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
  click("capture-read");
  expect(control("capture-close")).toHaveFocus();
  await act(async () => {
    if (cause === "hidden") {
      const spy = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      try { document.dispatchEvent(new Event("visibilitychange")); } finally { spy.mockRestore(); }
    } else if (cause === "permission") fleet.setState({ ptyPresets: [ptyMultiple] });
    else if (cause === "vault") vault.setState({ requiresUnlock: true, securityEpoch: 31 });
    else click("capture-close");
  });
  await act(async () => { release({ text: "late result" }); });
  absent("capture");
  absent("capture-text");
  absent("follow");
  expect(screen.queryByText("late result")).toBeNull();
  expect(actions()).toHaveLength(2);
});

it("discloses the longer retention at creation and original approval and requires fresh consent if disabled", async () => {
  await session();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (id: string, value: string) =>
    fireEvent.change(screen.getByTestId("fleet-new-run-" + id), { target: { value } });
  change("project", "example");
  change("objective", "Explain the public example");
  change("agent", "pty:aider");
  expect(control("capture-plan")).toHaveTextContent("64 KiB");
  expect(screen.getByTestId("fleet-new-run-scope")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
  const permission = await screen.findByTestId("fleet-approve-pty");
  expect(control("capture-notice")).toHaveTextContent("overwritten output");
  expect(permission).not.toBeChecked();
  const approve = screen.getByTestId("fleet-plan-approve");
  expect(approve).toBeDisabled();
  fireEvent.click(permission);
  expect(approve).toBeEnabled();
  act(() => fleet.setState({ ptyPresets: [{ ...ptyMultiple, viewport: true }] }));
  expect(approve).toBeDisabled();
  expect(permission).not.toBeChecked();
  absent("capture-notice");
});

// Core has already rotated the cursor before this IPC response reaches the view.
function deferredPage(controlId = "capture-read") {
  let finish!: (result: CapturePage) => void;
  let page!: CapturePage;
  invoke.mockImplementationOnce((_, args) => {
    page = ptyFixture(args, request.generation) as CapturePage;
    return new Promise<CapturePage>((resolve) => { finish = resolve; });
  });
  click(controlId);
  expect(control("capture-close")).toHaveFocus();
  expect(page.status).toBe("capture");
  return { page, release: (changes = {}) => act(async () => { finish({ ...page, ...changes }); }) };
}

const closes = () => actions().filter((action) => action.capture?.kind === "close");
const releaseOf = (cursor: string) => ({ ...request, capture: { kind: "close", cursor } });

it.each(["cancel", "timeout", "empty"])("closes the exact late cursor once on %s without restoring input", async (cause) => {
  await open();
  if (cause === "timeout") vi.useFakeTimers();
  if (cause === "empty") fireEvent.change(control("capture-query"), { target: { value: "Not present" } });
  const pending = deferredPage();
  if (cause === "timeout") {
    act(() => vi.advanceTimersByTime(15_001));
    expect(control("capture-error")).toBeVisible();
  } else click("capture-close");
  expect(closes()).toEqual([]);
  await pending.release();
  expect(closes()).toEqual([releaseOf(pending.page.cursor)]);
  if (cause === "timeout") click("capture-close");
  expect(control("read")).toHaveFocus();
  absent("capture-text");
  absent("follow");
  expect(actions()).toHaveLength(3);
});

it("retires the rotated cursor if a move resolves after Escape", async () => {
  await open();
  click("capture-read");
  await find("capture-text");
  const pending = deferredPage("capture-older");
  fireEvent.keyDown(control("capture-close"), { key: "Escape" });
  await pending.release();
  expect(closes()).toEqual([releaseOf(pending.page.source), releaseOf(pending.page.cursor)]);
  expect(control("read")).toHaveFocus();
  absent("capture-text");
  absent("follow");
});

function changeSubscription() {
  const { subscriptionId } = fleet.getState();
  fleet.setState({ subscriptionId: "replacement" });
  fleet.setState({ subscriptionId });
}

it.each(["open", "pending"])("discards a capture (%s) through a transient subscription change", async (phase) => {
  await open();
  if (phase === "open") {
    click("capture-read");
    await find("capture-text");
  }
  const pending = phase === "pending" ? deferredPage() : undefined;
  act(changeSubscription);
  if (pending) await pending.release();
  absent("capture");
  absent("capture-text");
  absent("follow");
  expect(closes()).toEqual([]);
  expect(control("read")).toHaveFocus();
});

it.each(["subscription", "vault", "window", "source", "text", "generation", "expired"])(
  "never releases a late cursor on changed %s", async (cause) => {
    await open();
    const pending = deferredPage();
    click("capture-close");
    act(() => {
      if (cause === "subscription") changeSubscription();
      if (cause === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      }
      if (cause === "window") {
        fleet.setState({ windowLabel: "other" });
        fleet.setState({ windowLabel: "main" });
      }
    });
    if (cause === "expired") vi.spyOn(Date, "now").mockReturnValue(pending.page.expiresAtMs);
    await pending.release(cause === "source" ? { source: "b".repeat(64) }
      : cause === "text" ? { text: pending.page.text.replace("two", "old") }
      : cause === "generation" ? { generation: "other" } : {});
    expect(closes()).toEqual([]);
    absent("capture");
    absent("follow");
  },
);

it("does not let a cancelled read close a newer capture even with an aliased cursor", async () => {
  await open();
  const delayed = deferredPage();
  click("capture-close");
  click("read");
  await find("screen");
  click("capture-open");
  const next = deferredPage();
  await next.release();
  await find("capture-text");
  await delayed.release({ cursor: next.page.cursor });
  expect(closes()).toEqual([]);
  click("capture-older");
  expect(await find("capture-text")).toHaveTextContent("Only the middle page");
});

it("rejects same-size text that contradicts the original reviewed tail", async () => {
  await open();
  const delayed = deferredPage();
  await delayed.release({ text: delayed.page.text.replace("two", "old") });
  expect(screen.queryByText(/Public example old/)).toBeNull();
  expect(control("capture-error")).toBeVisible();
  expect(control("capture-close")).toHaveFocus();
  absent("capture-text");
  expect(closes()).toEqual([]);
  click("capture-close");
  expect(control("read")).toHaveFocus();
});

it("rejects a changed older page even with a new cursor and unchanged UTF-8 range and match totals", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow&viewport=1&capture=revisit");
  await open();
  fireEvent.change(control("capture-query"), { target: { value: "Public example" } });
  click("capture-read");
  expect(await find("capture-text")).toHaveTextContent("Public example two");
  expect(control("capture-range")).toHaveTextContent("8193–12288");
  click("capture-older");
  expect(await find("capture-text")).toHaveTextContent("Old heading");
  click("capture-newer");
  expect(await find("capture-error")).toHaveTextContent("could not be verified");
  absent("capture-text");
  absent("capture-range");
  absent("capture-info");
  expect(control("capture-close")).toHaveFocus();
  click("capture-close");
  expect(control("read")).toHaveFocus();
  absent("follow");
  click("read");
  expect(await find("follow")).toHaveValue("");
  expect(actions().every((action) => !action.answer && !action.propose)).toBe(true);
});

it("keeps the original terminal tail if the IPC object changes after review", async () => {
  let raw!: PtyFrame;
  invoke.mockImplementation(async (command, args) => {
    const result = await invokeOrchestration(command, args);
    if (command === "orchestration_pty_review" && !args.request.capture) raw = result as PtyFrame;
    return result;
  });
  await open();
  const delayed = deferredPage();
  raw.text = raw.text.replace("two", "old");
  await delayed.release({ text: delayed.page.text.replace("two", "old") });
  expect(await find("capture-error")).toBeVisible();
  absent("capture-text");
  expect(closes()).toEqual([]);
});

it.each(["cancel", "subscription", "vault"])("rechecks the owner during page verification on %s", async (cause) => {
  await open();
  let finish!: (value: ArrayBuffer) => void;
  const digest = vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(() =>
    new Promise((resolve) => { finish = resolve; }));
  const delayed = deferredPage();
  await delayed.release();
  expect(digest).toHaveBeenCalledTimes(1);
  expect(control("capture-close")).toHaveFocus();
  absent("capture-text");
  if (cause === "cancel") click("capture-close");
  if (cause === "subscription") act(changeSubscription);
  if (cause === "vault") {
    act(() => {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    });
  }
  await act(async () => { finish(new ArrayBuffer(32)); });
  expect(closes()).toEqual(cause === "cancel" ? [releaseOf(delayed.page.cursor)] : []);
  absent("capture");
  absent("follow");
  expect(control("read")).toBeEnabled();
});
