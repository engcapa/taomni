import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const locale = getLocale();
const url = window.location.href;
const key = (id: string) => "fleet-" + id;
const get = (id: string) => screen.getByTestId(key(id));
const find = (id: string) => screen.findByTestId(key(id));
const absent = (id: string) => expect(screen.queryByTestId(key(id))).toBeNull();
const click = (id: string) => fireEvent.click(get(id));
const input = (id: string, value: string) => fireEvent.change(get(id), { target: { value } });
const requests = () => invoke.mock.calls.filter(([name]) => name === "orchestration_local_workbook").map(([, args]) => args.request);
const calls = () => requests().map((r) => r.command.type);
const choose = ["workbook", "word", "csv", "file-pair"] as const;
const kind = { workbook: "XLSX", word: "DOCX", csv: "CSV", "file-pair": "two files" };
const fixtures: Record<string, string> = { workbook: "owner-workbook", wordTable: "owner-word-table", csv: "owner-csv", filePair: "owner-file-pair" };

function hold() {
  let resume!: () => void;
  const waiting = new Promise<void>((resolve) => { resume = resolve; });
  return { waiting, release: async () => act(async () => { resume(); await waiting; }) };
}

// A real main subscription can advertise all four choices. Route each
// direct file request to its existing isolated example, never to a file.
async function dispatch(name: string, args: Record<string, unknown> = {}) {
  if (name === "orchestration_subscribe") {
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(name, args);
    snap.windowLabel = "main";
    Object.assign(snap.settings, { ownerWorkbook: true, ownerWordTable: true, ownerCsvRange: true, ownerFilePair: true });
    return snap;
  }
  if (name !== "orchestration_local_workbook") return invokeOrchestration(name, args);
  const fixture = fixtures[(args.request as { kind?: string }).kind ?? "workbook"];
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture);
  return invokeOrchestration(name, args);
}

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=owner-workbook");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(dispatch);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await find("task-item-T-141");
  click("settings-btn");
  await find("workbook-choose");
  expect(calls()).toEqual([]);
  for (const name of choose) expect(get(name + "-choose")).toBeEnabled();
}

async function showWorkbook() {
  click("workbook-choose");
  await find("workbook-sheet");
  input("workbook-sheet", "2");
  input("workbook-range", "A1:B2");
  click("workbook-review");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await find("workbook-cells")).toHaveTextContent("上海");
}

it.each(choose)("keeps %s as the only private review and navigates to its own stop control", async (name) => {
  await open();
  click(name + "-choose");
  await find(name + "-source");
  const next = choose[(choose.indexOf(name) + 1) % choose.length];
  for (const other of choose) expect(get(other + "-choose")).toBeDisabled();
  const status = get("owner-file-status");
  expect(status).toHaveTextContent(kind[name]);
  expect(status).not.toHaveTextContent(/quarterly|planning-notes|orchard|alpha|beta/);
  expect(get(next + "-choose")).toHaveAccessibleDescription(/one private file review/i);
  click(next + "-choose");
  click("owner-file-current");
  expect(get(name + "-stop")).toHaveFocus();
  expect(calls()).toEqual([name === "file-pair" ? "choosePair" : "choose"]);
  click(name + "-stop");
  expect(get(name + "-choose")).toHaveFocus();
  await waitFor(() => expect(get(next + "-choose")).toBeEnabled());
  absent("owner-file-current");
  click(next + "-choose");
  await find(next + "-source");
  expect(requests()[0].context).not.toBe(requests()[2].context);
  expect(calls()[1]).toBe("clear");
  absent(name + "-source");
});

it("locates a visible result without reading again and requires fresh CSV consent after release", async () => {
  await open();
  await showWorkbook();
  expect(get("word-choose")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(get("owner-file-status")).toHaveTextContent("一次只能");
  click("owner-file-current");
  expect(get("workbook-clear")).toHaveFocus();
  expect(get("workbook-cells")).toHaveTextContent("上海");
  expect(calls()).toEqual(["choose", "review", "read", "reveal", "check"]);
  click("workbook-clear");
  absent("workbook-cells");
  await waitFor(() => expect(get("csv-choose")).toBeEnabled());
  click("csv-choose");
  await find("csv-range");
  input("csv-range", "A1");
  click("csv-review");
  const confirm = await screen.findByTestId("confirm-dialog-message");
  expect(confirm).toHaveTextContent("orchard.csv");
  expect(confirm).not.toHaveTextContent(/quarterly|上海/);
  absent("csv-cells");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await find("csv-cells")).toHaveTextContent("Region");
  expect(calls().filter((name) => name === "read")).toHaveLength(2);
});

it("keeps an unresolved picker separate from a second choice and discards its late metadata", async () => {
  const picker = hold();
  invoke.mockImplementation(async (name, args) => {
    const response = await dispatch(name, args);
    if (args?.request?.command.type === "choose" && !args.request.kind) await picker.waiting;
    return response;
  });
  await open();
  click("workbook-choose");
  await find("workbook-stop");
  click("workbook-stop");
  await act(async () => {});
  const busy = get("csv-choose").hasAttribute("disabled");
  const instruction = screen.queryByTestId(key("owner-file-status"))?.textContent;
  await picker.release();
  expect(busy).toBe(true);
  expect(instruction).toMatch(/system dialog/i);
  absent("workbook-source");
  await waitFor(() => expect(get("csv-choose")).toBeEnabled());
  expect(calls()).toEqual(["choose", "clear", "clear"]);
  expect(requests()[2].context).toBe(requests()[0].context);
});

it("lets the owner retry only a failed release after closing and reopening settings", async () => {
  const clearing = hold();
  let first = true;
  invoke.mockImplementation(async (name, args) => {
    if (first && args?.request?.command.type === "clear") {
      first = false;
      await clearing.waiting;
      return { context: "not-the-original", cleared: true };
    }
    return dispatch(name, args);
  });
  await open();
  await showWorkbook();
  click("workbook-clear");
  absent("workbook-cells");
  act(() => fleet.getState().setSettingsOpen(false));
  click("settings-btn");
  await find("word-choose");
  const busy = get("word-choose").hasAttribute("disabled");
  await clearing.release();
  expect(busy).toBe(true);
  expect(await find("owner-file-retry")).toBeEnabled();
  expect(get("owner-file-status")).toHaveTextContent(/could not confirm/i);
  expect(document.body).not.toHaveTextContent(/quarterly|上海|not-the-original/);
  click("owner-file-retry");
  await waitFor(() => expect(get("word-choose")).toBeEnabled());
  expect(requests().at(-1)).toEqual(requests().at(-2));
  expect(calls().filter((type) => type === "choose")).toHaveLength(1);
  click("word-choose");
  await find("word-source");
  expect(calls().at(-1)).toBe("choose");
});

it("retains same-format replacement and never lets a late release free a newer review", async () => {
  const prior = hold();
  let first = true;
  invoke.mockImplementation(async (name, args) => {
    if (first && args?.request?.command.type === "clear") {
      first = false;
      await prior.waiting;
      throw new Error("private data");
    }
    return dispatch(name, args);
  });
  await open();
  click("csv-choose");
  await find("csv-range");
  click("csv-stop");
  click("csv-choose");
  await find("csv-range");
  await prior.release();
  expect(requests()[0].context).not.toBe(requests()[2].context);
  absent("owner-file-retry");
  expect(get("word-choose")).toBeDisabled();
  expect(document.body).not.toHaveTextContent("private data");
  click("owner-file-current");
  expect(get("csv-stop")).toHaveFocus();
});

it.each(["subscription", "generation", "Vault", "capability"])("drops old release state on %s replacement", async (reason) => {
  const prior = hold();
  invoke.mockImplementation(async (name, args) => {
    if (args?.request?.command.type === "clear" && !args.request.kind) {
      await prior.waiting;
      throw new Error("obsolete");
    }
    return dispatch(name, args);
  });
  await open();
  await showWorkbook();
  if (reason === "Vault") act(() => vault.setState({ state: "locked" }));
  else if (reason === "capability") act(() => {
    const original = fleet.getState().capabilities;
    fleet.setState({ capabilities: original.filter((entry) => entry !== "viewer.ownerWorkbook") });
    fleet.setState({ capabilities: original });
  });
  else act(() => fleet.setState(reason === "subscription" ? { subscriptionId: "fresh" } : { generation: "fresh" }));
  absent("workbook-cells");
  if (reason === "Vault") act(() => vault.setState({ state: "unlocked", securityEpoch: 7 }));
  expect(await find("word-choose")).toBeEnabled();
  await prior.release();
  absent("owner-file-retry");
  absent("owner-file-status");
  expect(get("word-choose")).toBeEnabled();
});
