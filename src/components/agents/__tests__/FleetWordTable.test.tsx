import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { wordTableCapability } from "../../../lib/orchestration/localWordTable";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=owner-word-table";
const id = (key: string) => screen.getByTestId("fleet-word-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-word-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-word-" + key);
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_workbook").map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);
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
const digest = "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8";
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const choose = async () => {
  id("choose").focus();
  click("choose");
  expect(await shown("source")).toHaveTextContent("planning-notes.docx · 37997 bytes");
  expect(id("source")).toHaveTextContent(digest);
  expect(id("table")).toHaveFocus();
  expect(id("table")).toHaveValue("");
  expect(id("table")).toHaveTextContent("Table 1 · 2 × 2 (rows × columns)");
  expect(id("range")).toBeDisabled();
  expect(id("review")).toBeDisabled();
};
const prepare = async (area = "A2:B2") => {
  await choose();
  input("table", "1");
  input("range", area);
  click("review");
  return screen.findByTestId("confirm-dialog-message");
};
const approve = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

it("keeps the full source and area in a private, revocable main-window confirmation", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("No Worker, model, plugin or remote service");
  expect(screen.queryByTestId("fleet-workbook-choose")).toBeNull();
  const dialog = await prepare();
  expect(dialog).toHaveTextContent("Table 1 · 2 × 2 (rows × columns)");
  expect(dialog).toHaveTextContent("Range A2:B2 · 2 total including blank cells");
  expect(dialog).toHaveTextContent(digest);
  expect(calls()).toEqual(["choose", "reviewTable"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await shown("notice")).toHaveTextContent("Table review cancelled");
  expect(calls()).toEqual(["choose", "reviewTable", "clear"]);
  await waitFor(() => expect(id("choose")).toHaveFocus());
  await prepare();
  approve();
  const values = await shown("cells");
  expect(values).toHaveTextContent("Table 1 · A2:B2");
  expect(values).toHaveTextContent("Pilot");
  expect(values).toHaveTextContent("Ready");
  expect(values).not.toHaveTextContent(/Task|Status|Internal review/);
  expect(values.querySelector("a,button,script,img")).toBeNull();
  expect(calls().slice(3)).toEqual(["choose", "reviewTable", "read", "reveal", "check"]);
  expect(requests().every((v) => v.kind === "wordTable")).toBe(true);
  expect(requests()[4].command).toEqual({ type: "reviewTable", review: expect.any(String), table: 1, range: "A2:B2" });
  expect(requests()[5].command).toEqual({ type: "read", privateOnly: true, confirmed: true,
    review: requests()[4].command.review, decision: expect.any(String) });
  expect(requests()[6].command.decision).toEqual(requests()[5].command.decision);
  expect(requests()[0].context).not.toEqual(requests()[3].context);
  for (const value of [digest, "planning-notes.docx", "Pilot"]) {
    expect(JSON.stringify(fleet.getState())).not.toContain(value);
    expect(JSON.stringify(requests())).not.toContain(value);
  }
  expect(id("clear")).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(id("cells")).toHaveTextContent("表格 1 · A2:B2");
  expect(id("result")).toHaveTextContent("不可信文字");
  click("clear");
  expect(id("choose")).toHaveFocus();
  expect(absent("source")).toBeNull();
  expect(absent("cells")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
});

it("keeps invalid or composing input editable without approving anything", async () => {
  await open();
  await choose();
  input("table", "1");
  input("range", "A1:C2");
  fireEvent.blur(id("range"));
  expect(id("range")).toHaveAccessibleDescription(/inside this table/);
  click("review");
  expect(id("range")).toHaveFocus();
  expect(id("range")).toHaveAttribute("aria-invalid", "true");
  input("table", "");
  expect(id("range")).toHaveValue("");
  expect(absent("invalid")).toBeNull();
  input("table", "1");
  input("range", "B2");
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("range"), { key: "Enter", repeat: true });
  expect(calls()).toEqual(["choose"]);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("B2 · 1 total");
  expect(calls()).toEqual(["choose", "reviewTable"]);
});

it("Escape in the range cancels only the DOCX review", async () => {
  await open();
  await choose();
  input("table", "1");
  input("range", "B2");
  fireEvent.keyDown(id("range"), { key: "Escape" });
  expect(id("choose")).toHaveFocus();
  expect(screen.getByTestId("fleet-settings-modal")).toBeInTheDocument();
  expect(calls()).toEqual(["choose", "clear"]);
});

it("cancels the active read before a late response could be revealed", async () => {
  await open("&holdWord=1");
  await prepare();
  approve();
  await waitFor(() => expect(calls().at(-1)).toBe("read"));
  expect(id("stop")).toHaveFocus();
  expect(id("progress")).toHaveTextContent("Checking the original file");
  await act(async () => { click("stop"); });
  expect(calls()).toEqual(["choose", "reviewTable", "read", "clear"]);
  expect(absent("cells")).toBeNull();
  expect(id("choose")).toHaveFocus();
});

it("discards changed sources, unsafe literals and unknown delivery before a fresh independent review", async () => {
  await open();
  for (const flag of ["wordChanged", "wordUnsafe", "wordLost"]) {
    window.history.replaceState({}, "", path + "&" + flag + "=1");
    await prepare();
    approve();
    expect(await shown("notice")).toHaveTextContent("The DOCX review is unavailable");
    expect(calls().slice(-2)).toEqual([flag === "wordChanged" ? "read" : "reveal", "clear"]);
    expect(absent("cells")).toBeNull();
    expect(document.body).not.toHaveTextContent("<img src=x>");
  }
  window.history.replaceState({}, "", path);
  await prepare("B1:B2");
  approve();
  expect(await shown("cells")).toHaveTextContent("Status");
  expect(id("cells")).not.toHaveTextContent("Pilot");
  expect(calls().filter((v) => v === "read")).toHaveLength(4);
});

it("retires a pending approval on subscription change and clears a visible projection on Vault lock", async () => {
  await open();
  await prepare();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls()).toEqual(["choose", "reviewTable", "clear"]);
  await prepare();
  approve();
  await shown("cells");
  act(() => vault.setState({ state: "locked" }));
  expect(absent("cells")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
});

it("removes visible content when the host revokes its earlier decision", async () => {
  await open("&wordRevoke=1");
  await prepare();
  approve();
  await shown("cells");
  expect(await screen.findByTestId("fleet-word-notice", {}, { timeout: 4000 })).toHaveTextContent("unavailable");
  expect(absent("cells")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(calls().slice(-2)).toEqual(["check", "clear"]);
});

it("requires independent main-window capability and discards a cancelled picker", async () => {
  await open("&wordCancel=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("Table review cancelled");
  expect(calls()).toEqual(["choose", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, ownerWordTable: true };
  expect(localCapabilities([wordTableCapability], "other", settings)).not.toContain(wordTableCapability);
  expect(localCapabilities([wordTableCapability], "main", { ...settings, ownerWordTable: false })).not.toContain(wordTableCapability);
  expect(localCapabilities([], "main", { ...settings, ownerWorkbook: true })).toEqual(["viewer.ownerWorkbook", wordTableCapability]);
  act(() => fleet.setState({ capabilities: ["viewer.ownerWorkbook"] }));
  expect(absent("choose")).toBeNull();
  expect(screen.getByTestId("fleet-workbook-choose")).toBeInTheDocument();
});
