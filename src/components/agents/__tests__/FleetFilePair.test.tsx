import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { filePairCapability } from "../../../lib/orchestration/localFilePair";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=owner-file-pair";
const id = (key: string) => screen.getByTestId("fleet-file-pair-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-file-pair-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-file-pair-" + key);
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

async function choose() {
  click("choose");
  const list = await shown("source");
  expect([...list.querySelectorAll("li")].map((el) => el.textContent)).toEqual(["alpha.csv", "beta.csv"]);
  expect(id("review")).toHaveFocus();
  expect(id("choose")).toBeDisabled();
  expect(absent("result")).toBeNull();
}

async function prepare() {
  await choose();
  click("review");
  return screen.findByTestId("confirm-dialog-message");
}

const approve = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

it("shows only the two original names until the owner approves in this window", async () => {
  await open();
  const message = await prepare();
  expect(message).toHaveTextContent("1. alpha.csv 2. beta.csv");
  expect(message).toHaveTextContent("UTC modification time");
  for (const raw of ["2024-01-", "20 bytes", "9 bytes", "/Users/", "private"]) {
    expect(message).not.toHaveTextContent(raw);
    expect(id("source")).not.toHaveTextContent(raw);
  }
  expect(calls()).toEqual(["choosePair", "reviewPair"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await shown("notice")).toHaveTextContent("Comparison cancelled");
  expect(absent("source")).toBeNull();
  await waitFor(() => expect(id("choose")).toHaveFocus());
  expect(calls()).toEqual(["choosePair", "reviewPair", "clear"]);
});

it("renders decimal sizes and UTC times with the exact checked comparison and clears both rows", async () => {
  await open();
  await prepare();
  approve();
  const table = await shown("attributes");
  expect([...table.querySelectorAll("tbody th, tbody td")].map((cell) => cell.textContent)).toEqual([
    "alpha.csv", "11", "2024-01-01T00:00:00.000Z", "beta.csv", "20", "2024-01-02T00:00:00.000Z",
  ]);
  expect(table.querySelector("a,button,input,iframe,img,script")).toBeNull();
  expect(id("difference")).toHaveTextContent("beta.csv is larger by 9 bytes.");
  expect(id("later")).toHaveTextContent("beta.csv has the later modification time.");
  expect(id("result")).toHaveTextContent("Matching attributes cannot prove identical contents.");
  expect(id("clear")).toHaveFocus();
  expect(calls()).toEqual(["choosePair", "reviewPair", "comparePair", "revealPair", "checkPair"]);
  expect(requests().every((r) => r.kind === "filePair")).toBe(true);
  click("clear");
  expect(absent("result")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
  expect(id("choose")).toHaveFocus();
});

it("keeps settings and authority intact on composition, Escape and cancel", async () => {
  await open();
  await choose();
  fireEvent.keyDown(id("review"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("review"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("review"), { key: "Enter", repeat: true });
  expect(calls()).toEqual(["choosePair"]);
  fireEvent.keyDown(id("review"), { key: "Escape" });
  expect(screen.getByTestId("fleet-settings-modal")).toBeInTheDocument();
  expect(absent("source")).toBeNull();
  expect(id("choose")).toHaveFocus();
  await choose();
  click("stop");
  expect(id("notice")).toHaveTextContent("Comparison cancelled");
  expect(calls()).toEqual(["choosePair", "clear", "choosePair", "clear"]);
  expect(requests()[0].context).not.toBe(requests()[2].context);
});

it("cancels a pending comparison before reveal without leaving a late result", async () => {
  await open("&holdFilePair=1");
  await prepare();
  approve();
  await waitFor(() => expect(calls().at(-1)).toBe("comparePair"));
  expect(id("stop")).toHaveFocus();
  expect(id("progress")).toHaveTextContent("Checking both files");
  await act(async () => { click("stop"); });
  expect(calls()).toEqual(["choosePair", "reviewPair", "comparePair", "clear"]);
  expect(absent("result")).toBeNull();
  expect(id("choose")).toHaveFocus();
});

it("does not render a substituted name or retry a lost claim and recovers with a new choice", async () => {
  await open();
  for (const flag of ["filePairChanged", "filePairLost"]) {
    window.history.replaceState({}, "", path + "&" + flag + "=1");
    await prepare();
    approve();
    expect(await shown("notice")).toHaveTextContent("Comparison unavailable");
    expect(calls().slice(-2)).toEqual(["revealPair", "clear"]);
    expect(absent("result")).toBeNull();
    expect(absent("source")).toBeNull();
    expect(document.body).not.toHaveTextContent("replacement.csv");
  }
  window.history.replaceState({}, "", path);
  await prepare();
  approve();
  expect(await shown("difference")).toHaveTextContent("9 bytes");
  expect(calls().filter((v) => v === "revealPair")).toHaveLength(3);
});

it("removes a visible comparison on the next failed poll and requires a new selection", async () => {
  await open("&filePairRevoke=1");
  await prepare();
  approve();
  await shown("result");
  const notice = await screen.findByTestId("fleet-file-pair-notice", {}, { timeout: 4000 });
  expect(notice).toHaveTextContent("Comparison unavailable");
  expect(calls().slice(-2)).toEqual(["checkPair", "clear"]);
  expect(absent("source")).toBeNull();
  expect(absent("result")).toBeNull();
});

it("discards the approval dialog on subscription change and the visible result on Vault lock", async () => {
  await open();
  await prepare();
  const original = requests()[0].subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls()).toEqual(["choosePair", "reviewPair", "clear"]);
  expect(requests().at(-1).subscriptionId).toBe(original);
  await prepare();
  approve();
  await shown("result");
  act(() => vault.setState({ state: "locked" }));
  expect(absent("choose")).toBeNull();
  expect(absent("result")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
  expect(requests().at(-1).subscriptionId).toBe("replacement");
});

it("removes stale capabilities on secondary windows, lost authorization and a cancelled system picker", async () => {
  await open("&filePairCancel=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("Comparison cancelled");
  expect(calls()).toEqual(["choosePair", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, ownerFilePair: true };
  expect(localCapabilities([filePairCapability], "other", settings)).not.toContain(filePairCapability);
  expect(localCapabilities([filePairCapability], "main", { ...settings, ownerFilePair: false })).not.toContain(filePairCapability);
  expect(localCapabilities([], "main", settings)).toEqual([filePairCapability]);
  window.history.replaceState({}, "", path);
  await choose();
  act(() => fleet.setState({ capabilities: ["viewer.ownerCsvRange"] }));
  expect(absent("choose")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
  expect(screen.getByTestId("fleet-csv-choose")).toBeInTheDocument();
});

it("uses the owner's language for both the decision and labeled result", async () => {
  setLocale("zh-CN");
  await open();
  expect(id("choose")).toHaveTextContent("选择两份文件");
  const message = await prepare();
  expect(message).toHaveTextContent("UTC 修改时间");
  expect(message).toHaveTextContent("两分钟内有效");
  approve();
  expect(await shown("difference")).toHaveTextContent("beta.csv 大 9 字节");
  expect(id("later")).toHaveTextContent("beta.csv 的修改时间较晚");
  expect(id("result")).toHaveTextContent("属性相同不能证明正文相同");
});

it("expires the original unapproved pair even when successful checks keep arriving", async () => {
  await open();
  vi.useFakeTimers();
  await act(async () => { click("choose"); });
  expect(id("review")).toHaveFocus();
  await act(async () => { await vi.advanceTimersByTimeAsync(119000); });
  expect(id("source")).toHaveTextContent("alpha.csv");
  expect(calls().at(-1)).toBe("checkPair");
  await act(async () => { await vi.advanceTimersByTimeAsync(1001); });
  expect(absent("source")).toBeNull();
  expect(absent("result")).toBeNull();
  expect(id("notice")).toHaveTextContent("two-minute review expired");
  expect(id("choose")).toHaveFocus();
  expect(calls().at(-1)).toBe("clear");
  expect(calls()).not.toContain("comparePair");
});
