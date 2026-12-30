import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import {
  chooseWorkbook, clearWorkbook, parseArea, readWorkbook, reviewWorkbook, type Review, type Workbook,
} from "../../../lib/orchestration/localWorkbook";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=owner-workbook";
const id = (key: string) => screen.getByTestId("fleet-workbook-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-workbook-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-workbook-" + key);
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_workbook").map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);
const owner = { context: crypto.randomUUID(), generation: "g", subscriptionId: "sub" };
beforeEach(() => {
  window.history.replaceState({}, "", path);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  vi.useRealTimers();
  setLocale(locale);
});

async function open(extra = "") {
  window.history.replaceState({}, "", path + extra);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await shown("choose");
  expect(calls()).toEqual([]);
}
const digest = "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f";
const choose = async () => {
  id("choose").focus();
  click("choose");
  expect(await shown("source")).toHaveTextContent("quarterly.xlsx · 7115 bytes");
  expect(id("source")).toHaveTextContent(digest);
  expect(id("sheet")).toHaveFocus();
  expect(id("sheet")).not.toHaveTextContent("Internal");
  expect(id("sheet")).toHaveValue("");
};
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const approve = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const prepare = async (sheet = "2", area = "A1:B2") => {
  await choose();
  input("sheet", sheet);
  input("range", area);
  click("review");
  const details = await screen.findByTestId("confirm-dialog-message");
  expect(details).toHaveTextContent(area);
  expect(details).toHaveTextContent(digest);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
};
const example = (): Workbook => ({
  context: owner.context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 90000, digest,
  name: "quarterly.xlsx", bytes: 7115, sheets: [{ index: 1, name: "Totals" }, { index: 2, name: "Inventory" }],
});
const binding = (file: Workbook) => ({ context: file.context, review: file.review, expiresAtMs: file.expiresAtMs });
const receipt = (file: Workbook): Review => ({
  ...binding(file), sheet: file.sheets[1], range: "A1:B2", width: 2, height: 2, decision: crypto.randomUUID(),
});

it("requires a new sheet and full range decision for every disclosure and never stores the projection in the workspace", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("Only you can approve one range");
  await prepare();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Worksheet Inventory · A1:B2 · 4 cells including blanks");
  expect(calls()).toEqual(["choose", "review"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await shown("notice")).toHaveTextContent("Review cancelled");
  expect(calls()).toEqual(["choose", "review", "clear"]);
  await waitFor(() => expect(id("choose")).toHaveFocus());
  await prepare();
  approve();
  const values = await shown("cells");
  expect(calls().slice(3)).toEqual(["choose", "review", "read", "reveal", "check"]);
  expect(requests()[4].command).toEqual({ type: "review", review: expect.any(String), sheet: 2, range: "A1:B2" });
  expect(requests()[5].command).toEqual({ type: "read", confirmed: true, privateOnly: true,
    review: requests()[4].command.review, decision: expect.any(String) });
  expect(requests()[6].command.decision).toEqual(requests()[5].command.decision);
  expect(requests()[0].context).not.toBe(requests()[3].context);
  for (const expected of ["Inventory", "A1:B2", "Region", "Available", "上海", "true"]) expect(values).toHaveTextContent(expected);
  for (const hidden of ["Internal", "46353", "B2*2", "Keyboard", "Hidden worksheet"]) expect(values).not.toHaveTextContent(hidden);
  for (const secret of ["quarterly.xlsx", "Inventory", digest, "上海"]) {
    expect(JSON.stringify(fleet.getState())).not.toContain(secret);
    expect(JSON.stringify(requests())).not.toContain(secret);
  }
  expect(id("clear")).toHaveFocus();
  expect(id("choose")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(id("result")).toHaveTextContent("仅本人查看原始存储值");
  expect(id("cells")).toHaveTextContent("布尔值");
  click("clear");
  expect(absent("cells")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(id("choose")).toHaveFocus();
  expect(calls().at(-1)).toBe("clear");
});

it("validates on blur and submit, resets the dependent range and never submits while composing", async () => {
  await open();
  await choose();
  expect(id("range")).toBeDisabled();
  expect(id("review")).toBeDisabled();
  input("sheet", "1");
  input("range", "A1:I3");
  expect(absent("invalid")).toBeNull();
  expect(id("review")).toBeEnabled();
  fireEvent.blur(id("range"));
  expect(id("range")).toHaveAccessibleDescription(/valid uppercase/);
  click("review");
  expect(id("range")).toHaveFocus();
  expect(id("range")).toHaveAttribute("aria-invalid", "true");
  input("range", "A1:B3");
  expect(absent("invalid")).toBeNull();
  input("sheet", "2");
  expect(id("range")).toHaveValue("");
  input("range", "A1:B2");
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("range"), { key: "Enter", repeat: true });
  expect(calls()).toEqual(["choose"]);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  await screen.findByTestId("confirm-dialog-message");
  expect(calls()).toEqual(["choose", "review"]);
});

it("Escape in the range field cancels only the workbook review and restores the launching control", async () => {
  await open();
  await choose();
  input("sheet", "1");
  input("range", "B2");
  fireEvent.keyDown(id("range"), { key: "Escape" });
  expect(id("choose")).toHaveFocus();
  expect(screen.getByTestId("fleet-settings-modal")).toBeInTheDocument();
  expect(calls()).toEqual(["choose", "clear"]);
});

it("does not display any cached formula or formatted value and can recover through a separate choice", async () => {
  await open();
  for (const sheet of ["1", "2"]) {
    await prepare(sheet, "A1:C2");
    approve();
    expect(await shown("notice")).toHaveTextContent("Private workbook unavailable");
    expect(absent("cells")).toBeNull();
    expect(calls().slice(-4)).toEqual(["choose", "review", "read", "clear"]);
  }
  await prepare("1", "A35:C35");
  approve();
  expect(await shown("cells")).toHaveTextContent("Next page");
  expect(id("cells")).toHaveTextContent("Blank");
  expect(id("cells")).not.toHaveTextContent("Beyond L");
});

it("cancels a pending read without allowing the late completion to claim cells", async () => {
  await open("&holdBook=1");
  await prepare();
  approve();
  await waitFor(() => expect(calls().at(-1)).toBe("read"));
  expect(id("stop")).toHaveFocus();
  expect(id("progress")).toHaveTextContent("Checking the original file");
  await act(async () => { click("stop"); });
  expect(calls()).toEqual(["choose", "review", "read", "clear"]);
  expect(absent("cells")).toBeNull();
  expect(id("choose")).toHaveFocus();
});

it("refuses a changed original file and discards an unsafe host projection", async () => {
  await open("&bookChanged=1");
  await prepare();
  approve();
  await shown("notice");
  expect(calls()).not.toContain("reveal");
  window.history.replaceState({}, "", path + "&bookUnsafe=1");
  await prepare();
  approve();
  await shown("notice");
  expect(calls().slice(-2)).toEqual(["reveal", "clear"]);
  expect(absent("cells")).toBeNull();
  expect(document.body).not.toHaveTextContent("person@example.invalid");
});

it("clears a pending review on subscription replacement and visible cells on Vault lock", async () => {
  await open();
  await prepare();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls()).toEqual(["choose", "review", "clear"]);
  await prepare();
  approve();
  await shown("cells");
  act(() => vault.setState({ state: "locked" }));
  expect(absent("cells")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
});

it("a cancelled picker does not create a review and a raw Worker capability cannot enable this control", async () => {
  await open("&bookCancel=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("Review cancelled");
  expect(calls()).toEqual(["choose", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, ownerWorkbook: true };
  const action = "viewer.ownerWorkbook";
  expect(localCapabilities([action], "other", settings)).not.toContain(action);
  expect(localCapabilities([action], "main", { ...settings, ownerWorkbook: false })).not.toContain(action);
  expect(localCapabilities([], "main", settings)).toContain(action);
});

it("matches canonical Excel coordinates with the Core limit at both worksheet edges", () => {
  expect(parseArea("A1")?.addresses).toEqual(["A1"]);
  expect(parseArea("Z1:AA2")?.addresses).toEqual(["Z1", "AA1", "Z2", "AA2"]);
  const far = parseArea("XEW1048557:XFD1048576");
  expect(far?.addresses).toHaveLength(160);
  expect(far?.addresses.at(-1)).toBe("XFD1048576");
  for (const alias of ["A01", "A1:A1", "a1", "$A$1", "XFE1", "A0", "A1:B21", "A1:I1", "A1:B2\n", "Sheet!A1", "A1:A0"]) {
    expect(parseArea(alias)).toBeUndefined();
  }
});

it("rejects extra picker fields, duplicate sheets, changed file receipts and a changed review target", async () => {
  const item = example();
  const result = receipt(item);
  for (const patch of [
    { path: "/private/file.xlsx" }, { digest: digest.toUpperCase() }, { bytes: 4194305 },
    { name: "sheet.xlsm" }, { context: crypto.randomUUID() }, { expiresAtMs: Date.now() - 1 },
    { sheets: [] }, { sheets: [item.sheets[1]] }, { sheets: [item.sheets[0], { index: 2, name: "totals" }] },
    { sheets: [{ index: 1, name: "sample@example.invalid" }] },
  ]) {
    invoke.mockResolvedValueOnce({ ...item, ...patch });
    await expect(chooseWorkbook(owner)).rejects.toThrow();
  }
  for (const patch of [
    { decision: "bad" }, { sheet: item.sheets[0] }, { width: 3 }, { height: 1 },
    { range: "C1:D2" }, { expiresAtMs: item.expiresAtMs - 1 }, { cells: [] },
  ]) {
    invoke.mockResolvedValueOnce({ ...result, ...patch });
    await expect(reviewWorkbook(owner, item, 2, "A1:B2")).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ context: item.context, cleared: true, text: "extra" });
  await expect(clearWorkbook(owner, item.review)).rejects.toThrow();
});

it("withholds all cells for an invalid address, type, size, private value, delayed response or a duplicate field", async () => {
  const file = example();
  const decision = receipt(file);
  const { width: _w, height: _h, ...reply } = decision;
  const signal = new AbortController();
  const ready = { ...binding(file), decision: decision.decision, ready: true };
  const values = ["A1", "B1", "A2", "B2"].map((address) => ({ address, kind: "text", value: "safe" }));
  for (const patch of [
    { address: "A2" }, { value: "api-key" }, { value: "a＠b" }, { value: "=A2" },
    { value: "x".repeat(257) }, { kind: "number", value: "NaN" }, { kind: "boolean", value: "yes" },
    { kind: "formula" }, { hidden: false }, { kind: "blank" },
  ]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...reply, cells: [{ ...values[0], ...patch }, ...values.slice(1)] });
    await expect(readWorkbook(owner, file, decision, signal.signal)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...ready, cells: values });
  await expect(readWorkbook(owner, file, decision, signal.signal)).rejects.toThrow();
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...reply, cells: values })
    .mockResolvedValueOnce({ ...binding(file), decision: "stale", visible: true });
  await expect(readWorkbook(owner, file, decision, signal.signal)).rejects.toThrow();
  signal.abort();
  const prior = calls().length;
  await expect(readWorkbook(owner, file, decision, signal.signal)).rejects.toThrow();
  expect(calls()).toHaveLength(prior);
});
