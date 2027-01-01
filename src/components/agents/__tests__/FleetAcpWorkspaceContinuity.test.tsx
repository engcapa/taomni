import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OfflineAnswer } from "../../../lib/orchestration/acpOutput";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const original = { url: window.location.href, locale: getLocale() };
const command = "orchestration_acp_background";
const read = "fleet-output-read";
const submit = "confirm-dialog-confirm";
const status = "fleet-output-status";
const files = "fleet-turn-batch-contents";
const prior = "fleet-turn-file-prior";
const click = (id: string) => fireEvent.click(screen.getByTestId(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === command).map(([, args]) => args.request.action);
const writes = () => actions().filter(({ type }) => type.startsWith("follow") || type === "reportText");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(original.locale);
  window.history.replaceState({}, "", original.url);
});

async function open(formats = "&turnJsonl=prior&turnNdjson=pick") {
  window.history.replaceState({}, "", "/?fleetFixture=acp-linux-workspace&output=1&workspace=1&original=1"
    + "&follow=1&turnSeries=1&turnFile=known&turnWorkspace=choose" + formats);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId(read));
}

async function review(add: boolean) {
  await open();
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
  if (add) {
    click("fleet-turn-ndjson-pick");
    await screen.findByTestId(files, {}, { timeout: 6000 });
  }
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare measurements" } });
  if (add) {
    click("fleet-turn-batch-approve-1");
    click("fleet-turn-batch-approve-2");
    click("fleet-turn-file-retain");
  }
  click("fleet-turn-file-agree");
  if (add) click("fleet-turn-ndjson-consent");
  click("fleet-turn-jsonl-consent");
  click("fleet-follow-reuse");
  click("fleet-follow-consent");
  click("fleet-follow-review");
  await screen.findByTestId(submit);
  invoke.mockClear();
}

it.each(["release", "format", "snapshot", "answer", "expiry", "error"])(
  "stops before sending when the confirmed workspace has a changed %s", async (change) => {
    await review(true);
    invoke.mockImplementation(async (cmd, args) => {
      const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
      if (cmd !== command || args.request.action.type !== "readText") return reply;
      const history = reply.conversation!;
      if (change === "release") history.added!.release = "5".repeat(64);
      if (change === "format") history.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), ndjson: true };
      if (change === "snapshot") history.original!.files++;
      if (change === "answer") reply.messages.reverse();
      if (change === "expiry") reply.expiresAtMs--;
      if (change === "error") throw new Error("Original session unavailable");
      return reply;
    });
    await act(async () => { click(submit); });
    expect(writes()).toHaveLength(0);
    expect(await screen.findByTestId(status)).toHaveTextContent("Nothing was sent");
    expect(actions()).toEqual([{ type: "readText" }, {
      type: "dismissTurnFile", release: "2".repeat(64), review: "b".repeat(64),
    }]);
    absent(files);
    absent(prior);
    absent("fleet-follow-refresh");
    expect(screen.getByTestId(read)).toBeEnabled();
    invoke.mockImplementation(invokeOrchestration);
    click(read);
    expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
    expect(screen.getByTestId("fleet-turn-jsonl-consent")).not.toBeChecked();
    absent(files);
    expect(writes()).toHaveLength(0);
  },
);

it.each([true, false])("withdraws the final read after a brief revocation, with a fresh group = %s", async (add) => {
  await review(add);
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  await act(async () => { click(submit); });
  expect(actions()).toEqual([{ type: "readText" }]);
  expect(screen.getByTestId("fleet-output")).toHaveAttribute("aria-busy", "true");
  const before = fleet.getState();
  act(() => {
    fleet.setState({ capabilities: before.capabilities.filter((item) => item !== "acp.turnJsonl") });
    fleet.setState(before, true);
  });
  await waitFor(() => absent(prior));
  absent(status);
  expect(screen.getByTestId(read)).toBeEnabled();
  click(read);
  await screen.findByTestId(prior);
  await act(async () => finish());
  expect(screen.getByTestId("fleet-turn-jsonl-consent")).not.toBeChecked();
  expect(actions().filter(({ type }) => type === "dismissTurnFile")).toHaveLength(add ? 1 : 0);
  expect(writes()).toHaveLength(0);
  absent(status);
});

it("can reuse a verified history without reopening or resending the earlier group", async () => {
  await review(false);
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnJsonl"]);
  expect(writes()[0]).toMatchObject({ reviewedJsonl: true, approval: { kind: "reuse",
    added: { turn: 2, release: "f".repeat(64), files: 2, bytes: 51, jsonl: true },
  } });
  expect(await screen.findByTestId(status)).toHaveTextContent("Delivery is uncertain");
  absent(read);
});

it("times out checking a retained group without reporting an uncertain write or reusing the old decision", async () => {
  await review(false);
  vi.useFakeTimers();
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  await act(async () => { click(submit); });
  expect(actions()).toEqual([{ type: "readText" }]);
  await act(async () => { await vi.advanceTimersByTimeAsync(3001); });
  expect(screen.getByTestId(status)).toHaveTextContent("Nothing was sent");
  expect(screen.getByTestId(read)).toBeEnabled();
  await act(async () => finish());
  expect(writes()).toHaveLength(0);
  absent(prior);
});

it("hides a recovered NDJSON history which uses the answer review as its file release", async () => {
  await open("&turnNdjson=reviewAlias");
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer is available");
  absent("fleet-output-text");
  absent(prior);
  absent("fleet-turn-ndjson-consent");
  absent("fleet-follow-review");
  expect(screen.getByTestId(read)).toBeEnabled();
  expect(actions()).toEqual([{ type: "readText" }]);
});

it("checks a replacement note against the previous JSON Lines files and discards NDJSON consent", async () => {
  await review(true);
  await act(async () => { click("confirm-dialog-cancel"); });
  click("fleet-turn-batch-remove");
  expect(screen.getByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
  absent("fleet-turn-ndjson-consent");
  click("fleet-turn-file-pick");
  await screen.findByTestId("fleet-turn-file-preview", {}, { timeout: 6000 });
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare the earlier figures with this public note" } });
  for (const id of ["fleet-turn-file-agree", "fleet-turn-file-retain", "fleet-follow-reuse", "fleet-follow-consent"]) {
    expect(screen.getByTestId(id)).not.toBeChecked();
    click(id);
  }
  expect(screen.getByTestId("fleet-follow-review")).toBeDisabled();
  click("fleet-turn-jsonl-consent");
  click("fleet-follow-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("examples/summary.md");
  expect(message).toHaveTextContent("all JSON Lines values are public");
  expect(message).not.toHaveTextContent("NDJSON");
  invoke.mockClear();
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnJsonl"]);
  expect(writes()[0]).toMatchObject({ reviewedJsonl: true, approval: { kind: "extend",
    known: [{ files: 2, jsonl: true }], added: { turn: 3, bytes: 51 },
  } });
  expect(writes()[0]).not.toHaveProperty("reviewedNdjson");
  expect(await screen.findByTestId(status)).toHaveTextContent("File delivery could not be verified");
  absent("fleet-follow-review");
});

const quotedPick = "fleet-turn-quoted-table-pick";
const quotedConsent = "fleet-turn-quoted-table-consent";
const plainConsent = "fleet-turn-table-consent";

it.each([true, false])("confirms both CSV decisions independently, with the quoted group first = %s", async (quotedFirst) => {
  setLocale("zh-CN");
  await open(quotedFirst ? "&turnQuotedTables=prior&turnTables=pick" : "&turnTables=prior&turnQuotedTables=pick");
  const previous = quotedFirst ? "每个字段都带双引号" : "不带引号";
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 份" + previous + "的公开 CSV 表格");
  expect(screen.getByTestId("fleet-turn-quoted-table-hint")).toHaveTextContent("每个列名和每个值都要用一对英文双引号括起");
  expect(screen.getByTestId("fleet-turn-quoted-table-hint")).toHaveTextContent("整组编码后最多 24 KiB");
  expect(screen.getByTestId("fleet-turn-table-pick")).toHaveTextContent("选择不带引号的公开 CSV 表格");
  click(quotedFirst ? "fleet-turn-table-pick" : quotedPick);
  const contents = await screen.findByTestId(files, {}, { timeout: 6000 });
  if (!quotedFirst) {
    expect(contents).toHaveTextContent("含表头共 2 行 · CRLF · 末行已换行");
    expect(contents).toHaveTextContent("含表头共 2 行 · LF · 末行未换行");
  }
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare both measurements" } });
  for (const id of ["fleet-turn-batch-approve-1", "fleet-turn-batch-approve-2", "fleet-turn-file-agree",
    "fleet-follow-reuse", "fleet-follow-consent"]) click(id);
  expect(screen.getByTestId(quotedConsent)).toBeDisabled();
  expect(screen.getByTestId(plainConsent)).toBeDisabled();
  click("fleet-turn-file-retain");
  for (const id of ["fleet-follow-reuse", "fleet-follow-consent"]) {
    expect(screen.getByTestId(id)).not.toBeChecked();
    click(id);
  }
  click(quotedFirst ? plainConsent : quotedConsent);
  expect(screen.getByTestId("fleet-follow-review")).toBeDisabled();
  click(quotedFirst ? quotedConsent : plainConsent);
  expect(screen.getByTestId("fleet-follow-review")).toBeEnabled();
  click("fleet-follow-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("我已核实不带引号的 CSV 表格中所有值均可公开");
  expect(message).toHaveTextContent("我已核实带双引号的 CSV 表格中所有值均可公开");
  if (!quotedFirst) expect(message).toHaveTextContent("含表头共 2 行 · LF · 末行未换行");
  invoke.mockClear();
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnQuotedTables"]);
  expect(writes()[0]).toMatchObject({ reviewedQuotedTables: true, reviewedTables: true, reviewedSources: false,
    reviewedRecords: false, reviewedTsv: false, reviewedJsonl: false, reviewedNdjson: false,
    approval: { kind: "workspace", known: [{ [quotedFirst ? "quotedTables" : "tables"]: true, turn: 2 }],
      added: { [quotedFirst ? "tables" : "quotedTables"]: true, turn: 3 } } });
  expect(JSON.stringify(writes())).not.toMatch(/\.csv|-0\.4000|0\.50|sample,value/);
});

it("never offers fully quoted CSV under a legacy permit or accepts an ungranted quoted history", async () => {
  await open("&turnTables=prior");
  expect(await screen.findByTestId(prior)).toHaveTextContent("public CSV tables without quotes");
  absent(quotedPick);
  absent(quotedConsent);
  const caps = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: [...caps, "acp.turnQuotedTables"] }));
  act(() => fleet.setState({ capabilities: caps }));
  await waitFor(() => absent(prior));
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), quotedTables: true };
    return reply;
  });
  click(read);
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer is available");
  absent("fleet-output-text");
  absent(quotedConsent);
  absent(plainConsent);
  absent("fleet-follow-review");
  expect(writes()).toHaveLength(0);
});

it("discards a quoted CSV decision if the last check replaces it with an ordinary CSV marker", async () => {
  await open("&turnQuotedTables=prior&turnTables=pick");
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 fully quoted public CSV tables");
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Check the exported measurements" } });
  for (const id of ["fleet-turn-file-agree", quotedConsent, "fleet-follow-reuse", "fleet-follow-consent",
    "fleet-follow-review"]) click(id);
  await screen.findByTestId(submit);
  invoke.mockClear();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), tables: true };
    return reply;
  });
  await act(async () => { click(submit); });
  expect(await screen.findByTestId(status)).toHaveTextContent("Nothing was sent");
  expect(actions()).toEqual([{ type: "readText" }]);
  absent(prior);
  absent(quotedConsent);
  click(read);
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 fully quoted public CSV tables");
  expect(screen.getByTestId(quotedConsent)).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it.each([true, false])("keeps approvals for each .json shape separate, standalone object first = %s", async (objectFirst) => {
  setLocale("zh-CN");
  await open(objectFirst ? "&turnObjects=prior&turnRecords=pick" : "&turnRecords=prior&turnObjects=pick");
  const previous = objectFirst ? "单对象" : "数组";
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 份公开 JSON " + previous + "文件");
  expect(screen.getByTestId("fleet-turn-object-hint")).toHaveTextContent("每份只能含一个扁平对象，可分多行");
  expect(screen.getByTestId("fleet-turn-object-hint")).toHaveTextContent("整组编码后最多 24 KiB");
  expect(screen.getByTestId("fleet-turn-record-pick")).toHaveTextContent("选择公开 JSON 数组文件");
  click(objectFirst ? "fleet-turn-record-pick" : "fleet-turn-object-pick");
  const contents = await screen.findByTestId(files, {}, { timeout: 6000 });
  if (!objectFirst) {
    expect(contents).toHaveTextContent("1 个对象 · 2 个字段 · 共 4 行 · CRLF · 末行已换行");
    expect(contents).toHaveTextContent("1 个对象 · 2 个字段 · 共 3 行 · LF · 末行未换行");
  }
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare the public samples" } });
  for (const id of ["fleet-turn-batch-approve-1", "fleet-turn-batch-approve-2", "fleet-turn-file-agree",
    "fleet-follow-reuse", "fleet-follow-consent"]) click(id);
  const arrayCheck = "fleet-turn-record-consent";
  const objectCheck = "fleet-turn-object-consent";
  expect(screen.getByTestId(arrayCheck)).toBeDisabled();
  expect(screen.getByTestId(objectCheck)).toBeDisabled();
  click("fleet-turn-file-retain");
  for (const id of ["fleet-follow-reuse", "fleet-follow-consent"]) {
    expect(screen.getByTestId(id)).not.toBeChecked();
    click(id);
  }
  click(objectFirst ? arrayCheck : objectCheck);
  expect(screen.getByTestId("fleet-follow-review")).toBeDisabled();
  click(objectFirst ? objectCheck : arrayCheck);
  expect(screen.getByTestId("fleet-follow-review")).toBeEnabled();
  click("fleet-follow-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("我已核实 JSON 单对象文件中所有值均可公开");
  expect(message).toHaveTextContent("我已核实全部 JSON 数组记录均为公开信息");
  if (!objectFirst) expect(message).toHaveTextContent("1 个对象 · 2 个字段 · 共 3 行 · LF · 末行未换行");
  invoke.mockClear();
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnObjects"]);
  expect(writes()[0]).toMatchObject({ reviewedObjects: true, reviewedRecords: true, reviewedSources: false,
    reviewedTables: false, reviewedQuotedTables: false, reviewedTsv: false, reviewedJsonl: false, reviewedNdjson: false,
    approval: { kind: "workspace", known: [{ [objectFirst ? "objects" : "records"]: true, turn: 2 }],
      added: { [objectFirst ? "records" : "objects"]: true, turn: 3 } } });
  expect(JSON.stringify(writes())).not.toMatch(/\.json|-0\.4000|"sample":1|"ratio":/);
});

it("rejects object history on an array-only host and keeps standalone selection unavailable", async () => {
  await open("&turnRecords=prior");
  expect(await screen.findByTestId(prior)).toHaveTextContent("each containing an array");
  absent("fleet-turn-object-pick");
  absent("fleet-turn-object-consent");
  const before = fleet.getState();
  act(() => {
    fleet.setState({ subscriptionId: "changed" });
    fleet.setState(before, true);
  });
  await waitFor(() => absent(prior));
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), objects: true };
    return reply;
  });
  click(read);
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer is available");
  absent("fleet-output-text");
  absent("fleet-follow-review");
  expect(writes()).toHaveLength(0);
});

it("discards a standalone JSON decision if the final check reports an array with the same release", async () => {
  await open("&turnObjects=prior&turnRecords=pick");
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON objects");
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Check the public records" } });
  for (const id of ["fleet-turn-file-agree", "fleet-turn-object-consent", "fleet-follow-reuse", "fleet-follow-consent",
    "fleet-follow-review"]) click(id);
  await screen.findByTestId(submit);
  invoke.mockClear();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), records: true };
    return reply;
  });
  await act(async () => { click(submit); });
  expect(await screen.findByTestId(status)).toHaveTextContent("Nothing was sent");
  expect(actions()).toEqual([{ type: "readText" }]);
  absent(prior);
  absent("fleet-turn-object-consent");
  click(read);
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON objects");
  expect(screen.getByTestId("fleet-turn-object-consent")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

const columnConsent = "fleet-turn-column-consent";
const objectConsent = "fleet-turn-object-consent";

it.each([true, false])("reviews the column export and scalar object independently, columns first = %s", async (columnsFirst) => {
  setLocale("zh-CN");
  await open(columnsFirst ? "&turnColumns=prior&turnObjects=pick" : "&turnObjects=prior&turnColumns=pick");
  expect(await screen.findByTestId(prior)).toHaveTextContent(columnsFirst ? "2 份公开列式 JSON 文件" : "2 份公开 JSON 单对象文件");
  expect(screen.getByTestId("fleet-turn-column-hint")).toHaveTextContent("各列数组必须等长");
  expect(screen.getByTestId("fleet-turn-column-hint")).toHaveTextContent("整组编码后最多 24 KiB");
  expect(screen.getByTestId("fleet-turn-column-pick")).toHaveTextContent("选择公开列式 JSON 文件");
  click(columnsFirst ? "fleet-turn-object-pick" : "fleet-turn-column-pick");
  const contents = await screen.findByTestId(files, {}, { timeout: 6000 });
  if (!columnsFirst) {
    expect(contents).toHaveTextContent("3 列 · 2 次测量 · 共 5 行 · CRLF · 末行已换行");
    expect(contents).toHaveTextContent("2 列 · 1 次测量 · 无换行");
  }
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare the public samples" } });
  for (const id of ["fleet-turn-batch-approve-1", "fleet-turn-batch-approve-2", "fleet-turn-file-agree",
    "fleet-follow-reuse", "fleet-follow-consent"]) click(id);
  expect(screen.getByTestId(columnConsent)).toBeDisabled();
  expect(screen.getByTestId(objectConsent)).toBeDisabled();
  click("fleet-turn-file-retain");
  for (const id of ["fleet-follow-reuse", "fleet-follow-consent"]) {
    expect(screen.getByTestId(id)).not.toBeChecked();
    click(id);
  }
  click(columnsFirst ? objectConsent : columnConsent);
  expect(screen.getByTestId("fleet-follow-review")).toBeDisabled();
  click(columnsFirst ? columnConsent : objectConsent);
  expect(screen.getByTestId("fleet-follow-review")).toBeEnabled();
  click("fleet-follow-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("我已核实 JSON 单对象文件中所有值均可公开");
  expect(message).toHaveTextContent("我已核实列式 JSON 文件中的所有值均可公开");
  if (!columnsFirst) expect(message).toHaveTextContent("3 列 · 2 次测量 · 共 5 行 · CRLF · 末行已换行");
  invoke.mockClear();
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnColumns"]);
  expect(writes()[0]).toMatchObject({ reviewedColumns: true, reviewedObjects: true, reviewedRecords: false,
    reviewedSources: false, reviewedTables: false, reviewedQuotedTables: false, reviewedTsv: false, reviewedJsonl: false, reviewedNdjson: false,
    approval: { kind: "workspace", known: [{ [columnsFirst ? "columns" : "objects"]: true, turn: 2 }],
      added: { [columnsFirst ? "objects" : "columns"]: true, turn: 3 } } });
  expect(JSON.stringify(writes())).not.toMatch(/\.json|-0\.4000|3\.500|"ratio":/);
});

it("keeps column review unavailable when the host only granted scalar and array formats", async () => {
  await open("&turnObjects=prior&turnRecords=pick");
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON objects");
  absent("fleet-turn-column-pick");
  absent(columnConsent);
  const before = fleet.getState();
  act(() => {
    fleet.setState({ subscriptionId: "changed" });
    fleet.setState(before, true);
  });
  await waitFor(() => absent(prior));
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), columns: true };
    return reply;
  });
  click(read);
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer is available");
  absent("fleet-output-text");
  absent("fleet-follow-review");
  expect(writes()).toHaveLength(0);
});

it("drops a prior column approval when the last read replaces only its format marker", async () => {
  await open("&turnColumns=prior&turnObjects=pick");
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public column-oriented JSON files");
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Check the public columns" } });
  for (const id of ["fleet-turn-file-agree", columnConsent, "fleet-follow-reuse", "fleet-follow-consent", "fleet-follow-review"]) click(id);
  await screen.findByTestId(submit);
  invoke.mockClear();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
    reply.conversation!.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), objects: true };
    return reply;
  });
  await act(async () => { click(submit); });
  expect(await screen.findByTestId(status)).toHaveTextContent("Nothing was sent");
  expect(actions()).toEqual([{ type: "readText" }]);
  absent(prior);
  absent(columnConsent);
  click(read);
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public column-oriented JSON files");
  expect(screen.getByTestId(columnConsent)).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});
