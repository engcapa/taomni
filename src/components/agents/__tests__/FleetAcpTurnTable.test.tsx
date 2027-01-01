import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale, t } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { recordLayout } from "../FleetAcpTurnFile";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = { url: window.location.href, locale: getLocale() };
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

it("reports an unterminated last JSON Lines record without labeling other formats", () => {
  const added = { turn: 2, release: "b".repeat(64), bytes: 54, files: 2 };
  const row = '{"x":1,"valid":true}';
  for (const newline of ["\r\n", "\n"]) {
    const body = row + newline + row;
    const ending = newline.length === 2 ? "CRLF" : "LF";
    expect(recordLayout(t, { ...added, jsonl: true }, body)).toBe("2 records · " + ending + " · No final newline");
    expect(recordLayout(t, { ...added, ndjson: true }, body + newline)).toBe("2 records · " + ending + " · Final newline included");
    expect(recordLayout(t, added, body)).toBeUndefined();
    expect(recordLayout(t, { ...added, records: true }, body)).toBeUndefined();
  }
  setLocale("zh-CN");
  expect(recordLayout(t, { ...added, jsonl: true }, row)).toBe("1 条记录 · 无换行");
  expect(recordLayout(t, { ...added, jsonl: true }, row + "\n" + row)).toBe("2 条记录 · LF · 末行未换行");
});

it("counts fields separately from the physical lines of a single JSON measurement", () => {
  const added = { turn: 2, release: "b".repeat(64), bytes: 73, files: 2, objects: true as const };
  expect(recordLayout(t, added, '{"x":1,"ok":true}')).toBe("1 object · 2 fields · No line break");
  expect(recordLayout(t, added, '{\n "x":1,\r\n "y":2, "ok":true\n}')).toBe(
    "1 object · 3 fields · Lines 4 · LF + CRLF · No final newline",
  );
});

it("distinguishes measurements from line breaks in the column-oriented export", () => {
  const added = { turn: 2, release: "b".repeat(64), bytes: 99, files: 2, columns: true as const };
  const sample = '{\n "x":[-0,2],\r\n "ok":[true,false]\n}';
  expect(recordLayout(t, added, sample)).toBe("Columns 2 · Measurements 2 · Lines 4 · LF + CRLF · No final newline");
  expect(recordLayout(t, added, '{"x":[],"y":[]}')).toBeUndefined();
  setLocale("zh-CN");
  expect(recordLayout(t, added, sample + "\n")).toBe("2 列 · 2 次测量 · 共 4 行 · LF + CRLF · 末行已换行");
});

const families = [
  {
    label: "JSON Lines measurements", picker: "fleet-turn-jsonl-pick", consent: "fleet-turn-jsonl-consent",
    hint: "fleet-turn-jsonl-hint", query: "turnJsonl", pick: "pickTurnJsonl", follow: "followTurnJsonl",
    summary: "2 public JSON Lines files (96 bytes)", priorText: "2 public JSON Lines files", refused: "JSON Lines review failed",
    contents: ["data/sample.jsonl", "total.jsonl", '"value":-3.00', '"ratio":0.4'],
    review: ["data/sample.jsonl", '"value":-3.00', '"ratio":0.4', "all JSON Lines values are public"],
    hidden: /sample\.jsonl|total\.jsonl|-3\.00|"ratio":0\.4/, invalid: "drift", sizes: [73, 23],
    marker: { jsonl: true }, decisions: { reviewedJsonl: true, reviewedTsv: false, reviewedTables: false, reviewedRecords: false }, total: 96,
  },
  {
    label: "NDJSON measurements", picker: "fleet-turn-ndjson-pick", consent: "fleet-turn-ndjson-consent",
    hint: "fleet-turn-ndjson-hint", query: "turnNdjson", pick: "pickTurnNdjson", follow: "followTurnNdjson",
    summary: "2 public NDJSON files (97 bytes)", priorText: "2 public NDJSON files", refused: "NDJSON review failed",
    contents: ["data/sample.ndjson", "total.ndjson", '"value":-3.00', '"ratio":0.4'],
    review: ["data/sample.ndjson", '"value":-3.00', '"ratio":0.4', "all NDJSON values are public"],
    hidden: /sample\.ndjson|total\.ndjson|-3\.00|"ratio":0\.4/, invalid: "drift", sizes: [73, 24],
    marker: { ndjson: true }, decisions: { reviewedNdjson: true, reviewedJsonl: false, reviewedTsv: false, reviewedTables: false, reviewedRecords: false }, total: 97,
  },
  {
    label: "TSV measurements", picker: "fleet-turn-tsv-pick", consent: "fleet-turn-tsv-consent",
    hint: "fleet-turn-tsv-hint", query: "turnTsv", pick: "pickTurnTsv", follow: "followTurnTsv",
    summary: "2 public TSV files (42 bytes)", priorText: "2 public TSV files", refused: "TSV review failed",
    contents: ["data/sample.tsv", "total.tsv", "1 -3 true", "5 0.4"],
    review: ["data/sample.tsv", "1 -3 true", "5 0.4", "all TSV values are public"],
    hidden: /sample\.tsv|total\.tsv|5\t0\.4/, invalid: "drift", sizes: [25, 17],
    marker: { tsv: true }, decisions: { reviewedTsv: true, reviewedTables: false, reviewedRecords: false }, total: 42,
  },
  {
    label: "CSV tables", picker: "fleet-turn-table-pick", consent: "fleet-turn-table-consent",
    hint: "fleet-turn-table-hint", query: "turnTables", pick: "pickTurnTables", follow: "followTurnTables",
    summary: "2 public tables (42 bytes)", priorText: "2 public CSV tables", refused: "Table review failed",
    contents: ["sample,value,ok", "data/sample.csv", "count,ratio", "5,0.4"],
    review: ["data/sample.csv", "sample,value,ok", "5,0.4", "all table values are public"],
    hidden: /sample\.csv|count,ratio|sample,value|5,0\.4/, invalid: "formula", sizes: [25, 17],
    marker: { tables: true }, decisions: { reviewedTables: true }, total: 42,
  },
  {
    label: "Fully quoted CSV tables", picker: "fleet-turn-quoted-table-pick", consent: "fleet-turn-quoted-table-consent",
    hint: "fleet-turn-quoted-table-hint", query: "turnQuotedTables", pick: "pickTurnQuotedTables", follow: "followTurnQuotedTables",
    summary: "2 fully quoted public CSV tables (66 bytes)", priorText: "2 fully quoted public CSV tables", refused: "Fully quoted CSV review failed",
    contents: ["data/one.csv", "two.csv", '"-0.4000"', '"0.50"', "2 lines including header · CRLF · Final newline included"],
    review: ["data/one.csv", '"-0.4000"', '"0.50"', "all fully quoted CSV values are public", "2 lines including header · LF · No final newline"],
    hidden: /one\.csv|two\.csv|-0\.4000|0\.50/, invalid: "formula", sizes: [40, 26],
    marker: { quotedTables: true }, total: 66,
    decisions: { reviewedQuotedTables: true, reviewedNdjson: false, reviewedJsonl: false, reviewedTsv: false, reviewedRecords: false, reviewedTables: false },
  },
  {
    label: "Column-oriented JSON measurements", picker: "fleet-turn-column-pick", consent: "fleet-turn-column-consent",
    hint: "fleet-turn-column-hint", query: "turnColumns", pick: "pickTurnColumns", follow: "followTurnColumns",
    summary: "2 public column-oriented JSON files (99 bytes)", priorText: "2 public column-oriented JSON files", refused: "Column review failed",
    contents: ["data/baseline.json", "observed.json", '"ratio":[-0.4000,-0]', '"x":[3.500]',
      "Columns 3 · Measurements 2 · Lines 5 · CRLF · Final newline included", "Columns 2 · Measurements 1 · No line break"],
    review: ["data/baseline.json", '"x":[3.500]', '"ratio":[-0.4000,-0]', "all values in the column-oriented JSON files are public",
      "Columns 3 · Measurements 2 · Lines 5 · CRLF · Final newline included", "Columns 2 · Measurements 1 · No line break"],
    hidden: /baseline\.json|observed\.json|-0\.4000|3\.500/, invalid: "ragged", sizes: [71, 28],
    marker: { columns: true }, total: 99,
    decisions: { reviewedColumns: true, reviewedObjects: false, reviewedQuotedTables: false, reviewedNdjson: false,
      reviewedJsonl: false, reviewedTsv: false, reviewedRecords: false, reviewedTables: false },
  },
  {
    label: "Standalone JSON objects", picker: "fleet-turn-object-pick", consent: "fleet-turn-object-consent",
    hint: "fleet-turn-object-hint", query: "turnObjects", pick: "pickTurnObjects", follow: "followTurnObjects",
    summary: "2 public JSON objects (73 bytes)", priorText: "2 public JSON objects", refused: "JSON object review failed",
    contents: ["data/before.json", "after.json", '"ratio": -0.4000', '"valid": false',
      "1 object · 2 fields · Lines 4 · CRLF · Final newline included", "1 object · 2 fields · Lines 3 · LF · No final newline"],
    review: ["data/before.json", '"count": 12', '"ratio": -0.4000', "all standalone JSON object values are public",
      "1 object · 2 fields · Lines 4 · CRLF · Final newline included", "1 object · 2 fields · Lines 3 · LF · No final newline"],
    hidden: /before\.json|after\.json|-0\.4000|valid": false/, invalid: "duplicate", sizes: [41, 32],
    marker: { objects: true }, total: 73,
    decisions: { reviewedObjects: true, reviewedQuotedTables: false, reviewedNdjson: false,
      reviewedJsonl: false, reviewedTsv: false, reviewedRecords: false, reviewedTables: false },
  },
  {
    label: "JSON records", picker: "fleet-turn-record-pick", consent: "fleet-turn-record-consent",
    hint: "fleet-turn-record-hint", query: "turnRecords", pick: "pickTurnRecords", follow: "followTurnRecords",
    summary: "2 public JSON files (60 bytes)", priorText: "2 public JSON files", refused: "Record review failed",
    contents: ['"value":-3', "data/sample.json", "total.json", '"ratio":0.4'],
    review: ["data/sample.json", '"sample":1', '"ratio":0.4', "all JSON records are public"],
    hidden: /sample\.json|total\.json|ratio|sample|0\.4/, invalid: "duplicate", sizes: [35, 25],
    marker: { records: true }, decisions: { reviewedRecords: true, reviewedTables: false }, total: 60,
  },
] as const;

describe.each(families)("$label", (family) => {
  const { picker, consent, follow } = family;

  async function open(mode: string, peer = "acp-linux-workspace", extension = "") {
    const prior = mode === "prior" || extension.includes("turnSources=prior") || extension.includes("turnTables=prior") || extension.includes("turnTsv=prior")
      || extension.includes("turnJsonl=prior") || extension.includes("turnNdjson=prior");
    window.history.replaceState({}, "", "/?fleetFixture=" + peer + "&output=1&workspace=1&original=1&follow=1&turnSeries=1"
      + "&turnFile=" + (prior ? "known" : "pick") + "&turnWorkspace=choose&" + family.query + "=" + mode + extension);
    resetOrchestrationStub();
    render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
    fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
    fireEvent.click(await screen.findByTestId("fleet-output-read"));
    await screen.findByTestId("fleet-output-text");
  }

  async function selectGroup() {
    expect(el(picker)).toBeEnabled();
    click(picker);
    // Both file digests finish asynchronously. Wait for the actual preview
    // before exercising focus, approval, withdrawal or a second format.
    return screen.findByTestId(files, {}, { timeout: 6000 });
  }

  async function review() {
    if (family.query === "turnObjects") expect(el(family.hint)).toHaveTextContent("one flat object");
    else expect(el(family.hint)).toHaveTextContent("128");
    if (family.query === "turnNdjson") expect(el(family.hint)).toHaveTextContent("including the last");
    el(picker).focus();
    const preview = await selectGroup();
    await waitFor(() => expect(preview).toHaveFocus());
    expect(el("fleet-turn-batch-summary")).toHaveTextContent(family.summary);
    for (const privateText of family.contents) {
      expect(preview).toHaveTextContent(privateText);
      expect(JSON.stringify(fleet.getState())).not.toContain(privateText);
    }
    edit("Compare the public measurements");
    expect(el(consent)).toBeDisabled();
    click(check[0]);
    expect(el(check[2])).toBeDisabled();
    click(check[1]);
    click(check[2]);
  }

  it.each(["acp-linux-workspace", "acp-text", "acp-macos"])("requires separate personal approval for %s", async (peer) => {
    await open("pick", peer);
    await review();
    permissions.forEach(click);
    expect(el(submit)).toBeDisabled();
    click(consent);
    expect(el(submit)).toBeEnabled();
    edit("Compare the measured values");
    for (const id of [...check, consent, ...permissions]) {
      expect(el(id)).not.toBeChecked();
      click(id);
    }
    el(submit).focus();
    click(submit);
    const modal = await screen.findByTestId("confirm-dialog-message");
    for (const text of family.review) {
      expect(modal).toHaveTextContent(text);
    }
    await act(async () => { click("confirm-dialog-cancel"); });
    await waitFor(() => expect(el(submit)).toHaveFocus());
    expect(actions(follow)).toHaveLength(0);
    click(submit);
    const approve = await screen.findByTestId(final);
    await act(async () => { fireEvent.click(approve); fireEvent.click(approve); });
    expect(await screen.findByTestId("fleet-output-status")).toHaveTextContent("could not be verified");
    expect(actions(family.pick)).toEqual([{ type: family.pick, review: "b".repeat(64), known: [] }]);
    const sent = actions(follow);
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ reviewedSources: false, ...family.decisions, useOriginal: true,
      approval: { kind: "workspace", added: { turn: 2, bytes: family.total, ...family.marker, files: 2 }, known: [] } });
    expect(sent[0].approval.entries.map((e: { bytes: number }) => e.bytes)).toEqual(family.sizes);
    expect(JSON.stringify(sent)).not.toMatch(family.hidden);
    expect(actions("followTurnWorkspace")).toHaveLength(0);
    expect(actions("followTurnSources")).toHaveLength(0);
    expect(actions(follow === "followTurnTables" ? "followTurnRecords" : "followTurnTables")).toHaveLength(0);
  });

  it.each(["cancel", "missing", family.invalid, "mixed", "bad", ...(family.query === "turnNdjson" ? ["unterminated"] : family.query === "turnColumns" ? ["duplicate"] : [])])("refuses %s and restores focus to the original picker", async (mode) => {
    await open(mode);
    el(picker).focus();
    click(picker);
    const result = await screen.findByTestId("fleet-turn-file-status", {}, { timeout: 6000 });
    if (mode !== "cancel") expect(result).toHaveTextContent(family.refused);
    absent(files);
    absent(consent);
    await waitFor(() => expect(el(picker)).toHaveFocus());
    expect(actions("dismissTurnFile")).toHaveLength(mode === "cancel" ? 0 : 1);
    expect(actions(follow)).toHaveLength(0);
  });

  it("keeps the old code decision independent from every newly selected file", async () => {
    await open("pick", "acp-macos", "&turnSources=prior");
    expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public source files");
    await review();
    expect(el(consent)).toBeDisabled();
    expect(el(code)).toBeDisabled();
    click("fleet-turn-file-retain");
    permissions.forEach(click);
    click(consent);
    expect(el(submit)).toBeDisabled();
    click(code);
    expect(el(submit)).toBeEnabled();
    click(consent);
    expect(el(submit)).toBeDisabled();
    click(consent);
    click(submit);
    await screen.findByTestId(final);
    await act(async () => { click(final); });
    expect(actions(follow)).toHaveLength(1);
    expect(actions(follow)[0]).toMatchObject({
      ...family.decisions, reviewedSources: true, approval: {
        known: [{ sources: true, files: 2 }], added: { files: 2, ...family.marker },
      },
    });
  });

  it("discards the pending review if file authority is withdrawn before reuse", async () => {
    await open("prior");
    expect(el("fleet-turn-file-prior")).toHaveTextContent(family.priorText);
    edit("Compare again");
    click("fleet-turn-file-agree");
    permissions.forEach(click);
    expect(el(submit)).toBeDisabled();
    click(consent);
    click(submit);
    const former = await screen.findByTestId(final);
    act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "acp." + family.query) }));
    await waitFor(() => absent(final));
    fireEvent.click(former);
    absent(consent);
    expect(actions(follow)).toHaveLength(0);
    expect(actions("followTurnWorkspace")).toHaveLength(0);
  });

  it("revokes the preview on lock and does not retain any bytes or a submission", async () => {
    await open("pick");
    await review();
    click(consent);
    act(() => vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: vault.getState().securityEpoch + 1 }));
    await waitFor(() => absent(files));
    absent(consent);
    expect(actions("dismissTurnFile")).toHaveLength(1);
    expect(actions(follow)).toHaveLength(0);
  });

  it.each(["subscription", "permission", "vault", "task"])("invalidates an open decision across a temporary %s change", async (cause) => {
    await open("pick");
    await review();
    permissions.forEach(click);
    click(consent);
    click(submit);
    const former = await screen.findByTestId(final);
    const state = fleet.getState();
    const before = vault.getState();
    act(() => {
      if (cause === "subscription") fleet.setState({ subscriptionId: "replacement" });
      if (cause === "permission") fleet.setState({ capabilities: state.capabilities.filter((cap) => cap !== "acp." + family.query) });
      if (cause === "task") fleet.setState({ selectedTaskId: null });
      if (cause === "vault") vault.setState({ transitionPending: true });
      fleet.setState(state, true);
      vault.setState(before, true);
    });
    await waitFor(() => absent(final));
    fireEvent.click(former);
    absent(files);
    absent(consent);
    expect(actions(follow)).toHaveLength(0);
    expect(actions("dismissTurnFile")).toHaveLength(1);
    expect(el("fleet-output-read")).toBeEnabled();
  });

  if (family.query === "turnNdjson" || family.query === "turnJsonl") {
    it("distinguishes physical line endings and record counts before approval and again in the dialog", async () => {
      await open("pick");
      await review();
      const second = family.query === "turnJsonl" ? "1 record · No line break" : "1 record · LF · Final newline included";
      function verify(container: HTMLElement) {
        expect(container).toHaveTextContent("2 records · CRLF · Final newline included");
        expect(container).toHaveTextContent(second);
      }
      verify(el(files));
      permissions.forEach(click);
      click(consent);
      click(submit);
      verify(await screen.findByTestId("confirm-dialog-message"));
      click("confirm-dialog-cancel");
      expect(actions(follow)).toHaveLength(0);
    });
  }

  if (family.query === "turnNdjson") {
    it("explains termination, retention and separate decisions in Chinese", async () => {
      setLocale("zh-CN");
      await open("pick", "acp-linux-workspace", "&turnJsonl=prior");
      expect(el(picker)).toHaveTextContent("选择公开 NDJSON 文件");
      expect(el(family.hint)).toHaveTextContent("每行（含末行）均须以 LF 或 CRLF 结束");
      expect(el("fleet-turn-file-prior")).toHaveTextContent("2 份公开 JSON Lines 文件");
      await selectGroup();
      expect(el("fleet-turn-batch-summary")).toHaveTextContent("2 份公开 NDJSON 文件，共 97 字节");
      expect(el(files)).toHaveTextContent("2 条记录 · CRLF · 末行已换行");
      expect(el(files)).toHaveTextContent("1 条记录 · LF · 末行已换行");
      edit("Compare the last two groups");
      check.forEach(click);
      click("fleet-turn-file-retain");
      permissions.forEach(click);
      click(consent);
      expect(el(submit)).toBeDisabled();
      click("fleet-turn-jsonl-consent");
      click(submit);
      const message = await screen.findByTestId("confirm-dialog-message");
      expect(message).toHaveTextContent("2 条记录 · CRLF · 末行已换行");
      expect(message).toHaveTextContent("1 条记录 · LF · 末行已换行");
      expect(message).toHaveTextContent("全部 JSON Lines 数据均可公开");
      expect(message).toHaveTextContent("全部 NDJSON 数据均可公开");
      click("confirm-dialog-cancel");
      expect(actions(follow)).toHaveLength(0);
    });
  }

  if (family.query === "turnJsonl" || family.query === "turnNdjson") {
    it("checks both kinds of line-delimited input even when the older selection is NDJSON", async () => {
      const priorNdjson = family.query === "turnJsonl";
      const previous = priorNdjson ? "ndjson" : "jsonl";
      await open("pick", "acp-text", priorNdjson ? "&turnNdjson=prior" : "&turnJsonl=prior");
      expect(el("fleet-turn-file-prior")).toHaveTextContent(priorNdjson ? "2 public NDJSON files" : "2 public JSON Lines files");
      await review();
      click("fleet-turn-file-retain");
      permissions.forEach(click);
      click(consent);
      expect(el(submit)).toBeDisabled();
      click("fleet-turn-" + previous + "-consent");
      click(submit);
      const message = await screen.findByTestId("confirm-dialog-message");
      expect(message).toHaveTextContent("all JSON Lines values are public");
      expect(message).toHaveTextContent("all NDJSON values are public");
      await act(async () => { click(final); });
      expect(actions("followTurnJsonl")).toHaveLength(0);
      expect(actions("followTurnNdjson")).toHaveLength(1);
      expect(actions("followTurnNdjson")[0]).toMatchObject({
        reviewedNdjson: true, reviewedJsonl: true, reviewedTsv: false, reviewedRecords: false, reviewedTables: false, reviewedSources: false,
        approval: { known: [{ [previous]: true, files: 2 }], added: { ...family.marker, files: 2 } },
      });
    });
  }

  if (family.query === "turnJsonl") {
    it("requires separate approval to retain TSV data while sharing new JSON Lines files", async () => {
      await open("pick", "acp-text", "&turnTsv=prior");
      expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public TSV files");
      await review();
      click("fleet-turn-file-retain");
      permissions.forEach(click);
      click(consent);
      expect(el(submit)).toBeDisabled();
      click("fleet-turn-tsv-consent");
      click(submit);
      const message = await screen.findByTestId("confirm-dialog-message");
      expect(message).toHaveTextContent("all JSON Lines values are public");
      expect(message).toHaveTextContent("all TSV values are public");
      await act(async () => { click(final); });
      expect(actions("followTurnTsv")).toHaveLength(0);
      expect(actions(follow)).toHaveLength(1);
      expect(actions(follow)[0]).toMatchObject({
        reviewedJsonl: true, reviewedTsv: true, reviewedRecords: false, reviewedTables: false, reviewedSources: false,
        approval: { known: [{ tsv: true, files: 2 }], added: { jsonl: true, files: 2 } },
      });
    });
  }

  if (family.query === "turnTsv") {
    it("keeps past CSV permission separate from a new TSV group", async () => {
      await open("pick", "acp-text", "&turnTables=prior");
      expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public CSV tables");
      await review();
      click("fleet-turn-file-retain");
      permissions.forEach(click);
      click(consent);
      expect(el(submit)).toBeDisabled();
      click("fleet-turn-table-consent");
      click(submit);
      const message = await screen.findByTestId("confirm-dialog-message");
      expect(message).toHaveTextContent("all table values are public");
      expect(message).toHaveTextContent("all TSV values are public");
      await act(async () => { click(final); });
      expect(actions("followTurnTables")).toHaveLength(0);
      expect(actions(follow)).toHaveLength(1);
      expect(actions(follow)[0]).toMatchObject({
        reviewedTsv: true, reviewedRecords: false, reviewedTables: true, reviewedSources: false,
        approval: { known: [{ tables: true, files: 2 }], added: { tsv: true, files: 2 } },
      });
    });
  }
  if (family.query === "turnTsv" || family.query === "turnJsonl" || family.query === "turnNdjson" || family.query === "turnQuotedTables" || family.query === "turnObjects" || family.query === "turnColumns") {
    it.each(["retained", "withdrawn"])("tracks an in-flight delivery when control is %s", async (mode) => {
      await open("pick");
      await review();
      permissions.forEach(click);
      click(consent);
      click(submit);
      await screen.findByTestId(final);
      let complete!: () => void;
      invoke.mockImplementation((command, args) => {
        if (command !== "orchestration_acp_background" || args?.request?.action?.type !== follow) {
          return invokeOrchestration(command, args);
        }
        return new Promise((resolve) => {
          const { action, ...target } = args.request;
          complete = () => resolve({ ...target, review: action.review, turn: 2, status: "followQueued",
            added: action.approval.added, original: action.original, expiresAtMs: Date.now() + 15_000 });
        });
      });
      await act(async () => { click(final); });
      await waitFor(() => expect(actions(follow)).toHaveLength(1));
      if (mode === "withdrawn") {
        const before = fleet.getState();
        act(() => {
          fleet.setState({ subscriptionId: "replaced" });
          fleet.setState(before, true);
        });
        expect(el("fleet-output-status")).toHaveTextContent("File delivery could not be verified");
      }
      await act(async () => complete());
      expect(el("fleet-output-status")).toHaveTextContent(mode === "withdrawn" ? "File delivery could not be verified" : "are queued");
      absent("fleet-output-read");
      absent(files);
      expect(actions("dismissTurnFile")).toHaveLength(0);
      expect(actions(follow)).toHaveLength(1);
    });

    it.each(["empty", "peer", "duplicate", "overlay"])("drops file review for an invalid %s state", async (cause) => {
      await open("pick");
      await review();
      const old = fleet.getState();
      const user = vault.getState();
      act(() => {
        if (cause === "empty") vault.setState({ state: "empty" });
        if (cause === "peer") fleet.setState({ acpV2Peer: { ...old.acpV2Peer!, isolation: "macos-wasi-workspace-v1" } });
        if (cause === "duplicate") fleet.setState({ runs: [...old.runs, ...old.runs] });
        if (cause === "overlay") fleet.setState({ settingsOpen: true });
        fleet.setState(old, true);
        vault.setState(user, true);
      });
      await waitFor(() => absent(files));
      expect(actions("dismissTurnFile")).toHaveLength(1);
      expect(actions(follow)).toHaveLength(0);
    });
  }

  if (family.query === "turnRecords") {
    it("keeps prior CSV consent distinct from the new JSON decision", async () => {
      await open("pick", "acp-text", "&turnTables=prior");
      expect(el("fleet-turn-file-prior")).toHaveTextContent("2 public CSV tables");
      await review();
      click("fleet-turn-file-retain");
      permissions.forEach(click);
      click(consent);
      expect(el(submit)).toBeDisabled();
      click("fleet-turn-table-consent");
      expect(el(submit)).toBeEnabled();
      click(submit);
      const message = await screen.findByTestId("confirm-dialog-message");
      expect(message).toHaveTextContent("all table values are public");
      expect(message).toHaveTextContent("all JSON records are public");
      await act(async () => { click(final); });
      expect(actions("followTurnTables")).toHaveLength(0);
      expect(actions(follow)).toHaveLength(1);
      expect(actions(follow)[0]).toMatchObject({
        reviewedRecords: true, reviewedTables: true, reviewedSources: false,
        approval: { known: [{ tables: true, files: 2 }], added: { records: true, files: 2 } },
      });
    });
  }
});
