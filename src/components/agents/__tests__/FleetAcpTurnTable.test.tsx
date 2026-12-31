import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = { url: window.location.href, locale: getLocale() };
const picker = "fleet-turn-table-pick";
const table = "fleet-turn-table-consent";
const code = "fleet-turn-source-consent";
const files = "fleet-turn-batch-contents";
const check = ["fleet-turn-batch-approve-1", "fleet-turn-batch-approve-2", "fleet-turn-file-agree"];
const permissions = ["fleet-follow-reuse", "fleet-follow-consent"];
const submit = "fleet-follow-review";
const final = "confirm-dialog-confirm";
const el = (id: string) => screen.getByTestId(id);
const click = (id: string) => fireEvent.click(el(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const edit = (value: string) => fireEvent.change(el("fleet-follow-text"), { target: { value } });
const actions = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_acp_background" && args.request.action.type === type)
  .map(([, args]) => args.request.action);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(original.locale);
  window.history.replaceState({}, "", original.url);
});

async function open(mode: string, peer = "acp-linux-workspace", extension = "") {
  const prior = mode === "prior" || extension.includes("turnSources=prior");
  window.history.replaceState({}, "", "/?fleetFixture=" + peer + "&output=1&workspace=1&original=1&follow=1&turnSeries=1"
    + "&turnFile=" + (prior ? "known" : "pick") + "&turnWorkspace=choose&turnTables=" + mode + extension);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-output-read"));
  await screen.findByTestId("fleet-output-text");
}

async function review() {
  expect(el("fleet-turn-table-hint")).toHaveTextContent("128");
  el(picker).focus();
  click(picker);
  const preview = await screen.findByTestId(files);
  await waitFor(() => expect(preview).toHaveFocus());
  expect(el("fleet-turn-batch-summary")).toHaveTextContent("2 public tables (42 bytes)");
  for (const privateText of ["sample,value,ok", "data/sample.csv", "count,ratio", "5,0.4"]) {
    expect(preview).toHaveTextContent(privateText);
    expect(JSON.stringify(fleet.getState())).not.toContain(privateText);
  }
  edit("Compare the public measurements");
  expect(el(table)).toBeDisabled();
  click(check[0]);
  expect(el(check[2])).toBeDisabled();
  click(check[1]);
  click(check[2]);
}

it.each(["acp-linux-workspace", "acp-text", "acp-macos"])("requires separate personal table approval for %s", async (peer) => {
  await open("pick", peer);
  await review();
  permissions.forEach(click);
  expect(el(submit)).toBeDisabled();
  click(table);
  expect(el(submit)).toBeEnabled();
  edit("Compare the measured values");
  for (const id of [...check, table, ...permissions]) {
    expect(el(id)).not.toBeChecked();
    click(id);
  }
  el(submit).focus();
  click(submit);
  const modal = await screen.findByTestId("confirm-dialog-message");
  for (const text of ["data/sample.csv", "sample,value,ok", "5,0.4", "all table values are public"]) {
    expect(modal).toHaveTextContent(text);
  }
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(submit)).toHaveFocus());
  expect(actions("followTurnTables")).toHaveLength(0);
  click(submit);
  const approve = await screen.findByTestId(final);
  await act(async () => { fireEvent.click(approve); fireEvent.click(approve); });
  expect(await screen.findByTestId("fleet-output-status")).toHaveTextContent("could not be verified");
  expect(actions("pickTurnTables")).toEqual([{ type: "pickTurnTables", review: "b".repeat(64), known: [] }]);
  const sent = actions("followTurnTables");
  expect(sent).toHaveLength(1);
  expect(sent[0]).toMatchObject({ reviewedSources: false, reviewedTables: true, useOriginal: true,
    approval: { kind: "workspace", added: { turn: 2, bytes: 42, tables: true, files: 2 }, known: [] } });
  expect(sent[0].approval.entries.map((e: { bytes: number }) => e.bytes)).toEqual([25, 17]);
  expect(JSON.stringify(sent)).not.toMatch(/sample\.csv|count,ratio|sample,value|5,0\.4/);
  expect(actions("followTurnWorkspace")).toHaveLength(0);
  expect(actions("followTurnSources")).toHaveLength(0);
});

it.each(["cancel", "missing", "formula", "mixed", "bad"])("refuses %s and restores focus to the original picker", async (mode) => {
  await open(mode);
  el(picker).focus();
  click(picker);
  const result = await screen.findByTestId("fleet-turn-file-status");
  if (mode !== "cancel") expect(result).toHaveTextContent("Table review failed");
  absent(files);
  absent(table);
  await waitFor(() => expect(el(picker)).toHaveFocus());
  expect(actions("dismissTurnFile")).toHaveLength(mode === "cancel" ? 0 : 1);
  expect(actions("followTurnTables")).toHaveLength(0);
});

it("keeps the old code decision independent from every newly selected table", async () => {
  await open("pick", "acp-macos", "&turnSources=prior");
  expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public source files");
  await review();
  expect(el(table)).toBeDisabled();
  expect(el(code)).toBeDisabled();
  click("fleet-turn-file-retain");
  permissions.forEach(click);
  click(table);
  expect(el(submit)).toBeDisabled();
  click(code);
  expect(el(submit)).toBeEnabled();
  click(table);
  expect(el(submit)).toBeDisabled();
  click(table);
  click(submit);
  await screen.findByTestId(final);
  await act(async () => { click(final); });
  expect(actions("followTurnTables")).toHaveLength(1);
  expect(actions("followTurnTables")[0]).toMatchObject({
    reviewedTables: true, reviewedSources: true, approval: {
      known: [{ sources: true, files: 2 }], added: { files: 2, tables: true },
    },
  });
});

it("discards the pending review if table authority is withdrawn before reuse", async () => {
  await open("prior");
  expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public CSV tables");
  edit("Compare again");
  click("fleet-turn-file-agree");
  permissions.forEach(click);
  expect(el(submit)).toBeDisabled();
  click(table);
  click(submit);
  const former = await screen.findByTestId(final);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "acp.turnTables") }));
  await waitFor(() => absent(final));
  fireEvent.click(former);
  absent(table);
  expect(actions("followTurnTables")).toHaveLength(0);
  expect(actions("followTurnWorkspace")).toHaveLength(0);
});

it("revokes the preview on lock and does not retain table bytes or a submission", async () => {
  await open("pick");
  await review();
  click(table);
  act(() => vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: vault.getState().securityEpoch + 1 }));
  await waitFor(() => absent(files));
  absent(table);
  expect(actions("dismissTurnFile")).toHaveLength(1);
  expect(actions("followTurnTables")).toHaveLength(0);
});
