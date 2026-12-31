import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { csvCapability } from "../../../lib/orchestration/localCsvRange";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=owner-csv";
const id = (key: string) => screen.getByTestId("fleet-csv-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-csv-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-csv-" + key);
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
const digest = "d64a26c93c0365048e5631c33e894af2b919407ffb4d9f92c5fa079ce5d05a7d";
const range = (value: string) => fireEvent.change(id("range"), { target: { value } });
const choose = async () => {
  click("choose");
  expect(await shown("source")).toHaveTextContent(digest);
  expect(id("review")).toBeDisabled();
  expect(id("range")).toHaveFocus();
  expect(id("range")).toHaveValue("");
  expect(id("choose")).toBeDisabled();
};
const prepare = async (area = "B2:D3") => {
  await choose();
  range(area);
  click("review");
  return screen.findByTestId("confirm-dialog-message");
};
const approve = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

it("shows only the source digest and physical layout until explicit consent", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("Workers, models and plugins receive nothing");
  const message = await prepare();
  expect(id("source")).toHaveTextContent("orchard.csv · 108 bytes");
  expect(id("layout")).toHaveTextContent("4 rows × 4 columns · UTF-8 with BOM · CRLF");
  expect(id("layout")).toHaveTextContent("Up to 2 lines per cell");
  expect(message).toHaveTextContent("Up to 2 lines per cell");
  expect(message).toHaveTextContent("Range B2:D3 · 6 cells including blanks");
  expect(message).toHaveTextContent(digest);
  expect(message).toHaveTextContent("Row 1 includes any headings");
  for (const raw of ["Red, blue", "Plum", "Region", "Orchard", "南方"]) {
    expect(message).not.toHaveTextContent(raw);
    expect(id("source")).not.toHaveTextContent(raw);
  }
  expect(absent("cells")).toBeNull();
  expect(calls()).toEqual(["choose", "reviewCsv"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await shown("notice")).toHaveTextContent("CSV review cancelled");
  expect(calls()).toEqual(["choose", "reviewCsv", "clear"]);
  await waitFor(() => expect(id("choose")).toHaveFocus());
});

it("renders an exact rectangle with original coordinates, literal quotes, zeroes and blanks", async () => {
  await open();
  await prepare();
  approve();
  const values = await shown("cells");
  expect(values).toHaveTextContent("CSV cells B2:D3");
  expect(values.querySelectorAll("tbody tr")).toHaveLength(2);
  expect(values.querySelectorAll("td")).toHaveLength(6);
  for (const [key, value] of Object.entries({
    B2: "Red, blue\nPlum", C2: "07", D2: "Blank", B3: 'Say "Hi"', C3: "南方", D3: "OK",
  })) {
    expect(values.querySelector('[data-address="' + key + '"]')?.textContent).toBe(value);
  }
  expect(values.querySelector("a,button,input,iframe,img,script")).toBeNull();
  for (const hidden of ["North", "South", "Flag", "Orchard"]) expect(values).not.toHaveTextContent(hidden);
  expect(id("clear")).toHaveFocus();
  expect(calls()).toEqual(["choose", "reviewCsv", "read", "reveal", "check"]);
  expect(requests().every((r) => r.kind === "csv")).toBe(true);
  click("clear");
  expect(absent("cells")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(id("choose")).toHaveFocus();
  expect(calls().at(-1)).toBe("clear");
});

it("rejects out-of-bounds addresses locally, ignores IME and repeat keys, and selects A1 as data", async () => {
  await open();
  await choose();
  range("A1:E4");
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(id("invalid")).toHaveTextContent("inside this CSV");
  expect(id("range")).toHaveFocus();
  expect(id("range")).toHaveAttribute("aria-invalid", "true");
  range("A1");
  expect(absent("invalid")).toBeNull();
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("range"), { key: "Enter", repeat: true });
  expect(calls()).toEqual(["choose"]);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Range A1");
  approve();
  const values = await shown("cells");
  expect(values.querySelectorAll("td")).toHaveLength(1);
  expect(values.querySelector("td")?.textContent).toBe("Region");
  expect(values).not.toHaveTextContent("Plan");
});

it("uses Escape and the cancel button without dismissing settings or reusing its range", async () => {
  await open();
  await choose();
  range("C3");
  fireEvent.keyDown(id("range"), { key: "Escape" });
  expect(id("choose")).toHaveFocus();
  expect(screen.getByTestId("fleet-settings-modal")).toBeInTheDocument();
  await choose();
  click("stop");
  expect(id("notice")).toHaveTextContent("CSV review cancelled");
  expect(calls()).toEqual(["choose", "clear", "choose", "clear"]);
});

it("does not reveal after cancellation while the owner read is pending", async () => {
  await open("&holdCsv=1");
  await prepare();
  approve();
  await waitFor(() => expect(calls().at(-1)).toBe("read"));
  expect(id("stop")).toHaveFocus();
  expect(id("progress")).toHaveTextContent("Checking the original file");
  await act(async () => { click("stop"); });
  expect(calls()).toEqual(["choose", "reviewCsv", "read", "clear"]);
  expect(absent("cells")).toBeNull();
  expect(id("choose")).toHaveFocus();
});

it("refuses changed, unsafe or uncertain responses and requires a new choice after each", async () => {
  await open();
  for (const flag of ["csvChanged", "csvUnsafe", "csvLost"]) {
    window.history.replaceState({}, "", path + "&" + flag + "=1");
    await prepare();
    approve();
    expect(await shown("notice")).toHaveTextContent("CSV review unavailable");
    expect(calls().slice(-2)).toEqual([flag === "csvChanged" ? "read" : "reveal", "clear"]);
    expect(absent("cells")).toBeNull();
    expect(document.body).not.toHaveTextContent("=HYPERLINK()");
  }
  window.history.replaceState({}, "", path);
  await prepare("D2");
  approve();
  const result = await shown("cells");
  expect(result.querySelector("td")?.textContent).toBe("Blank");
  expect(calls().filter((v) => v === "read")).toHaveLength(4);
});

it("does not transfer the dialog to a new subscription or retain visible values across a Vault lock", async () => {
  await open();
  await prepare();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls()).toEqual(["choose", "reviewCsv", "clear"]);
  await prepare();
  approve();
  await shown("cells");
  act(() => vault.setState({ state: "locked" }));
  expect(absent("cells")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
});

it("removes a visible projection as soon as the original broker revokes it", async () => {
  await open("&csvRevoke=1");
  await prepare();
  approve();
  await shown("cells");
  const revoked = await screen.findByTestId("fleet-csv-notice", {}, { timeout: 4000 });
  expect(revoked).toHaveTextContent("CSV review unavailable");
  expect(calls().slice(-2)).toEqual(["check", "clear"]);
  expect(absent("cells")).toBeNull();
  expect(absent("source")).toBeNull();
});

it("takes no raw or borrowed workbook grant and handles cancellation in the native chooser", async () => {
  await open("&csvCancel=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("CSV review cancelled");
  expect(calls()).toEqual(["choose", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, ownerCsvRange: true };
  expect(localCapabilities([csvCapability], "other", settings)).not.toContain(csvCapability);
  expect(localCapabilities([csvCapability], "main", { ...settings, ownerCsvRange: false })).not.toContain(csvCapability);
  expect(localCapabilities([], "main", { ...settings, ownerWorkbook: true, ownerWordTable: true })).toEqual([
    "viewer.ownerWorkbook", "viewer.ownerWordTable", csvCapability,
  ]);
  act(() => fleet.setState({ capabilities: ["viewer.ownerWordTable"] }));
  expect(absent("choose")).toBeNull();
  expect(screen.getByTestId("fleet-word-choose")).toBeInTheDocument();
});

it("keeps Chinese instructions, approval and the empty value label in the same window", async () => {
  setLocale("zh-CN");
  await open();
  expect(id("choose")).toHaveTextContent("选择 CSV 文件");
  const dialog = await prepare("D2");
  expect(dialog).toHaveTextContent("标题占第 1 行");
  expect(dialog).toHaveTextContent("4 行 × 4 列 · UTF-8 带 BOM · CRLF");
  approve();
  expect((await shown("cells")).querySelector("td")?.textContent).toBe("空白");
});
