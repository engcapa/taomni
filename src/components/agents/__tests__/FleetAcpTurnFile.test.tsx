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
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_acp_background";
const target = {
  generation: "browser-stub-gen-1", runId: "run-billing-1", taskId: "T-141",
  dispatchId: "disp-141", revision: "4", peerRef: "d".repeat(64),
};
const review = "b".repeat(64);
const added = { turn: 2, release: "f".repeat(64), bytes: 51 };
const digest = "1d3645585396e03ea50e94e85bb0691c5b1ba18d4ccdd4b0d1d72bcd533f8c87";
const excerpt = "Public example <b>plain text</b>\nSecond line 文字";
const label = "examples/summary.md";
const prompt = "Compare the public headings";
const el = (id: string) => screen.getByTestId(id);
const click = (id: string) => fireEvent.click(el(id));
const missing = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === command && args.request.action.type === type).map(([, args]) => args.request);
const read = "fleet-output-read";
const status = "fleet-output-status";
const file = "fleet-turn-file-";
const pick = file + "pick";
const body = file + "preview";
const agree = file + "agree";
const send = "fleet-follow-review";
const consent = "fleet-follow-consent";
const reuse = "fleet-follow-reuse";
const submit = "confirm-dialog-confirm";
const edit = (text = prompt) => fireEvent.change(el("fleet-follow-text"), { target: { value: text } });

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
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode = "acp-text&turnFile=pick", turn = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=" + mode + "&output=1&follow=" + turn);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId(read));
  await screen.findByTestId("fleet-output-text");
}

async function verifiedPreview(picker: string, expected: string) {
  const trigger = el(picker);
  expect(trigger).toBeEnabled();
  missing(expected);
  trigger.focus();
  fireEvent.click(trigger);
  expect(trigger).toBeDisabled();
  // Wait for the actual digest-checked content, just as for measurement groups.
  const preview = await screen.findByTestId(expected, {}, { timeout: 6000 });
  await waitFor(() => expect(preview).toHaveFocus());
  return preview;
}

async function select() {
  const preview = await verifiedPreview(pick, body);
  expect(preview.textContent).toBe(excerpt);
  expect(preview.querySelector("b")).toBeNull();
  expect(el(file + "name")).toHaveTextContent(label);
  expect(el(file + "digest")).toHaveTextContent(digest);
  expect(JSON.stringify(fleet.getState())).not.toContain(label);
  expect(JSON.stringify(fleet.getState())).not.toContain("Public example");
  expect(JSON.stringify(vault.getState())).not.toContain(digest);
}

async function confirm(original = false) {
  edit();
  expect(el(send)).toBeDisabled();
  click(agree);
  expect(el(send)).toBeDisabled();
  click(consent);
  if (original) {
    expect(el(send)).toBeDisabled();
    click(reuse);
  }
  expect(el(send)).toBeEnabled();
  el(send).focus();
  click(send);
  await screen.findByTestId(submit);
}

it("keeps all text and paths local to the review and withdraws a discarded selection", async () => {
  await open();
  expect(calls("pickTurnFile")).toHaveLength(0);
  expect(el("fleet-turn-file-location")).toHaveTextContent("Choose files stored locally");
  await select();
  expect(screen.queryByTestId("fleet-turn-file-location")).toBeNull();
  expect(calls("pickTurnFile")).toEqual([{ ...target, action: { type: "pickTurnFile", review } }]);
  expect(el(agree)).toBeDisabled();
  await confirm();
  expect(el("confirm-dialog-message")).toHaveTextContent("Second line 文字");
  expect(el("confirm-dialog-message")).toHaveTextContent(digest);
  click("confirm-dialog-cancel");
  await waitFor(() => expect(el(send)).toHaveFocus());
  expect(calls("followTurnFile")).toHaveLength(0);
  edit(prompt + " again");
  expect(el(agree)).not.toBeChecked();
  expect(el(consent)).not.toBeChecked();
  expect(el(send)).toBeDisabled();
  click(file + "remove");
  await screen.findByTestId(pick);
  expect(calls("dismissTurnFile")).toEqual([{ ...target, action: { type: "dismissTurnFile", review, release: added.release } }]);
  missing(body);
  missing(agree);
  click("fleet-follow-clear");
  expect(el("fleet-follow-text")).toHaveFocus();
});

it.each(["acp-text", "acp-linux", "acp-macos&workspace=1"])("reviews all three decisions and never fakes successful delivery on %s", async (mode) => {
  await open(mode + "&original=1&turnFile=pick");
  await select();
  await confirm(true);
  click(submit);
  expect(await screen.findByTestId(status)).toHaveTextContent("File delivery could not be verified");
  const workspace = mode.includes("workspace");
  expect(calls("followTurnFile")).toEqual([{ ...target, peerRef: (workspace ? "8" : mode === "acp-linux" ? "3" : "d").repeat(64), action: {
    type: "followTurnFile", review, text: prompt, confirmed: true, useOriginal: true,
    original: { kind: workspace ? "snapshot" : "document", files: workspace ? 3 : 1, release: "c".repeat(64) },
    approval: { kind: "add", added, digest, confirmed: true },
  } }]);
  expect(calls("dismissTurnFile")).toHaveLength(0);
  expect(calls("followText")).toHaveLength(0);
  expect(calls("followContext")).toHaveLength(0);
  missing(body);
  missing(read);
  missing(send);
});

it.each(["verified", "stale"])("distinguishes a %s queue receipt from delivery", async (kind) => {
  await open();
  await select();
  await confirm();
  invoke.mockResolvedValueOnce({ ...target, status: "followQueued", review, turn: 2,
    added: { ...added, bytes: kind === "stale" ? 1 : 51 }, expiresAtMs: Date.now() + 45_000 });
  click(submit);
  expect(await screen.findByTestId(status)).toHaveTextContent(kind === "stale"
    ? "File delivery could not be verified" : "Delivery is still unconfirmed");
  expect(calls("followTurnFile")).toHaveLength(1);
  missing(send);
});

it.each(["cancel", "mismatch"])("handles a %s result without inheriting earlier approval", async (mode) => {
  await open("acp-text&turnFile=" + mode);
  edit();
  click(consent);
  expect(el(send)).toBeEnabled();
  click(pick);
  expect(await screen.findByTestId(file + "status")).toHaveTextContent(mode === "cancel"
    ? "Selection cancelled" : "could not be verified");
  expect(el(consent)).not.toBeChecked();
  expect(el(send)).toBeDisabled();
  missing(body);
  missing(agree);
  expect(calls("followTurnFile")).toHaveLength(0);
});

it("confirms prior receipt without republishing a file or offering another picker", async () => {
  await open("acp-macos&turnFile=known");
  expect(el(file + "prior")).toHaveTextContent("51 bytes in turn 2");
  missing(pick);
  missing(body);
  await confirm();
  click(submit);
  await screen.findByTestId(status);
  const request = calls("followTurnFile");
  expect(request).toHaveLength(1);
  expect(request[0].action.approval).toEqual({ kind: "reuse", added, confirmed: true });
  expect(request[0].action.useOriginal).toBe(false);
  expect(JSON.stringify(request)).not.toContain(digest);
  expect(calls("pickTurnFile")).toHaveLength(0);
});

it("keeps both disclosures readable at the limit without authorizing a ninth turn", async () => {
  await open("acp-macos&workspace=1&original=1&turnFile=known", "last");
  expect(el("fleet-follow-original")).toHaveTextContent("3 public files");
  expect(el(file + "prior")).toHaveTextContent("51 bytes");
  expect(el("fleet-output-accept")).toBeEnabled();
  missing(pick);
  missing(send);
  act(() => setLocale("zh-CN"));
  expect(el(file + "prior")).toHaveTextContent("第 2 轮接收");
});

it.each(["capability", "window", "vault", "task"])("withdraws a modal and the exact file on %s change", async (reason) => {
  await open();
  await select();
  await confirm();
  act(() => {
    if (reason === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "acp.turnDocument") });
    else if (reason === "window") fleet.setState({ windowLabel: "other" });
    else if (reason === "task") fleet.setState({ selectedTaskId: "T-142" });
    else vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
  });
  await waitFor(() => missing(submit));
  missing(body);
  expect(calls("followTurnFile")).toHaveLength(0);
  expect(calls("dismissTurnFile")).toHaveLength(1);
});

it("dismisses a late selection only for the old answer after it was hidden", async () => {
  await open();
  let resolve!: (reply: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  click(pick);
  expect(el(send)).toBeDisabled();
  click(read);
  missing(body);
  await act(async () => resolve({ ...target, review, status: "turnFileReady", relative: label, digest,
    added, expiresAtMs: Date.now() + 30_000, text: excerpt }));
  await waitFor(() => expect(calls("dismissTurnFile")).toHaveLength(1));
  expect(calls("followTurnFile")).toHaveLength(0);
  missing(body);
});

const list = [added, { turn: 4, release: "1".repeat(64), bytes: 207 }];
const retain = file + "retain";

it.each(["known", "many"])("requires separate reuse, new disclosure and question approvals with %s earlier files", async (mode) => {
  await open("acp-text&turnSeries=1&turnFile=" + mode);
  const known = mode === "known" ? [added] : list;
  const turn = mode === "known" ? 3 : 6;
  for (const item of known) expect(el(file + "prior")).toHaveTextContent("Turn " + item.turn + " added " + item.bytes + " bytes");
  await select();
  expect(calls("pickTurnFile")).toHaveLength(0);
  expect(calls("pickFollowingFile")).toEqual([{ ...target, action: { type: "pickFollowingFile", review, known } }]);
  expect(el(retain)).toBeDisabled();
  edit();
  click(agree);
  click(consent);
  expect(el(send)).toBeDisabled();
  click(retain);
  expect(el(consent)).not.toBeChecked();
  click(consent);
  expect(el(send)).toBeEnabled();
  click(send);
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const item of known) expect(dialog).toHaveTextContent("Turn " + item.turn);
  expect(dialog).toHaveTextContent(prompt);
  expect(dialog).toHaveTextContent(digest);
  click(submit);
  await screen.findByTestId(status);
  const submitted = calls("followTurnFile");
  expect(submitted).toHaveLength(1);
  expect(submitted[0].action.approval).toEqual({ kind: "extend", known,
    added: { turn, release: "2".repeat(64), bytes: 51 }, confirmed: true, digest });
  for (const hidden of [label, excerpt]) expect(JSON.stringify(submitted)).not.toContain(hidden);
  expect(el(status)).toHaveTextContent("could not");
});

it("drops the earlier approval with the new file on removal and can still reuse only the old copies", async () => {
  await open("acp-macos&workspace=1&original=1&turnFile=many&turnSeries=1");
  await select();
  edit();
  click(agree);
  click(retain);
  click(reuse);
  click(consent);
  expect(el(send)).toBeEnabled();
  click(file + "remove");
  await waitFor(() => expect(calls("dismissTurnFile")).toHaveLength(1));
  missing(body);
  missing(retain);
  for (const id of [agree, reuse, consent]) expect(el(id)).not.toBeChecked();
  expect(el(send)).toBeDisabled();
  click(agree);
  click(reuse);
  click(consent);
  click(send);
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("207 bytes");
  expect(dialog).not.toHaveTextContent(digest);
  click(submit);
  await screen.findByTestId(status);
  const submitted = calls("followTurnFile");
  expect(submitted).toHaveLength(1);
  expect(submitted[0].action.approval).toEqual({ kind: "reuseAll", known: list, confirmed: true });
  expect(submitted[0].action.original.files).toBe(3);
  expect(JSON.stringify(submitted)).not.toContain(digest);
});

it("removes a later file and the decision when the separate capability is withdrawn", async () => {
  await open("acp-text&turnSeries=1&turnFile=many");
  await select();
  edit();
  click(agree);
  click(retain);
  click(consent);
  click(send);
  await screen.findByTestId(submit);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "acp.turnDocumentSeries") }));
  await waitFor(() => missing(submit));
  missing(body);
  missing(retain);
  expect(calls("followTurnFile")).toHaveLength(0);
  expect(calls("dismissTurnFile")).toHaveLength(1);
});

const group = "fleet-turn-batch-";
const groupPick = group + "pick";
const groupContents = group + "contents";
const checkOne = group + "approve-1";
const checkTwo = group + "approve-2";
const groupPreset = "acp-macos&workspace=1&original=1&turnSeries=1&turnFile=pick&turnWorkspace=";

async function selectGroup() {
  const contents = await verifiedPreview(groupPick, groupContents);
  expect(contents).toHaveTextContent("docs/current.md");
  expect(contents).toHaveTextContent("Selected public text <b>one</b>");
  expect(contents).toHaveTextContent("changes/next.txt");
  expect(contents).toHaveTextContent("Second public text 新しい例");
  expect(contents.querySelector("b")).toBeNull();
  expect(el(group + "summary")).toHaveTextContent("2 files (71 bytes)");
  for (const item of ["docs/current.md", "Second public text"]) {
    expect(JSON.stringify(fleet.getState())).not.toContain(item);
  }
}

async function decideGroup(prior = false) {
  await selectGroup();
  edit();
  click(checkOne);
  expect(el(agree)).toBeDisabled();
  click(checkTwo);
  expect(el(agree)).toBeEnabled();
  click(agree);
  if (prior) {
    click(reuse);
    click(consent);
    expect(el(send)).toBeDisabled();
    click(retain);
    expect(el(reuse)).not.toBeChecked();
    expect(el(consent)).not.toBeChecked();
    expect(el(send)).toBeDisabled();
  }
  click(reuse);
  click(consent);
  expect(el(send)).toBeEnabled();
  el(send).focus();
  click(send);
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const expected of ["docs/current.md", "changes/next.txt", "Selected public text", "Second public text", "71 bytes", prompt]) {
    expect(message).toHaveTextContent(expected);
  }
}

it.each(["acp-macos", "acp-linux-workspace"])("separates earlier versions, the first snapshot, two new texts and the question on %s", async (fixture) => {
  await open(groupPreset.replace("acp-macos", fixture).replace("turnFile=pick", "turnFile=known") + "prior");
  expect(el(file + "prior")).toHaveTextContent("group of 2 files (51 bytes)");
  await decideGroup(true);
  expect(calls("pickTurnWorkspace")[0].action.known).toEqual([{ ...added, files: 2 }]);
  expect(el("confirm-dialog-message")).toHaveTextContent("group of 2 files (51 bytes)");
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(send)).toHaveFocus());
  expect(calls("followTurnWorkspace")).toHaveLength(0);
  click(send);
  await screen.findByTestId(submit);
  click(submit);
  expect(await screen.findByTestId(status)).toHaveTextContent("could not be verified");
  const [request] = calls("followTurnWorkspace");
  expect(request.peerRef).toBe((fixture === "acp-macos" ? "8" : "4").repeat(64));
  expect(calls("followTurnWorkspace")).toHaveLength(1);
  expect(calls("followTurnFile")).toHaveLength(0);
  expect(request.action.approval).toEqual({
    kind: "workspace", confirmed: true, known: [{ ...added, files: 2 }],
    added: { turn: 3, release: "2".repeat(64), files: 2, bytes: 71 },
    entries: [
      { ordinal: 1, bytes: 40, digest: "c46d433db0439baef75cd06f1d96d83920fa80193b03e49db855cf44724c5e69", confirmed: true },
      { ordinal: 2, bytes: 31, digest: "85c787f43b7d03780d3ea26c63d04e716ca6b7de3fd41ee7523452c953740046", confirmed: true },
    ],
  });
  expect(request.action.original.files).toBe(3);
  for (const item of ["current.md", "next.txt", "public text", "新しい例"]) {
    expect(JSON.stringify(request)).not.toContain(item);
  }
  missing(groupContents);
  missing(submit);
});

it("requires fresh decisions on every edit and removes the entire group, including its grant", async () => {
  await open(groupPreset + "choose");
  await selectGroup();
  for (const id of [checkOne, checkTwo, agree]) expect(el(id)).toBeDisabled();
  edit();
  for (const id of [checkOne, checkTwo, agree, reuse, consent]) click(id);
  expect(el(send)).toBeEnabled();
  click(checkTwo);
  for (const id of [checkTwo, agree, reuse, consent]) expect(el(id)).not.toBeChecked();
  expect(el(checkOne)).toBeChecked();
  click(checkTwo);
  click(agree);
  edit(prompt + " again");
  for (const id of [checkOne, checkTwo, agree, reuse, consent]) expect(el(id)).not.toBeChecked();
  expect(el(send)).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(el(group + "summary")).toHaveTextContent("全部 2 份文件，共 71 字节");
  click(group + "remove");
  await waitFor(() => expect(calls("dismissTurnFile")).toHaveLength(1));
  expect(calls("dismissTurnFile")[0].action.release).toBe(added.release);
  missing(groupContents);
  expect(el(groupPick)).toBeEnabled();
  expect(calls("followTurnWorkspace")).toHaveLength(0);
});

it.each(["cancel", "bad"])("never presents a %s group as a successful file selection", async (reason) => {
  await open(groupPreset + reason);
  click(groupPick);
  expect(await screen.findByTestId(file + "status")).toHaveTextContent(reason === "cancel" ? "cancelled" : "could not be verified");
  expect(calls("dismissTurnFile")).toHaveLength(reason === "bad" ? 1 : 0);
  missing(groupContents);
  missing(agree);
  expect(el(send)).toBeDisabled();
});

it.each(["capability", "window", "vault"])("invalidates the complete workspace approval when %s changes", async (reason) => {
  await open(groupPreset + "choose");
  await decideGroup();
  const confirmButton = el(submit);
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked" });
    else if (reason === "window") fleet.setState({ windowLabel: "other" });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((cap) => cap !== "acp.turnWorkspace") });
  });
  await waitFor(() => missing(submit));
  fireEvent.click(confirmButton);
  missing(groupContents);
  expect(calls("dismissTurnFile")).toHaveLength(1);
  expect(calls("followTurnWorkspace")).toHaveLength(0);
});

it.each(["acp-text&workspace=1&original=1&turnSeries=1&turnFile=pick", "acp-macos&original=1&turnSeries=1&turnFile=pick&turnWorkspace=1"])(
  "does not offer a group with an ineligible configuration %s", async (mode) => {
  await open(mode);
  expect(el(pick)).toBeEnabled();
  missing(groupPick);
});

it("cancels a Linux follow-up confirmation when the original process loses its inline authority", async () => {
  await open(groupPreset.replace("acp-macos", "acp-linux-workspace") + "choose");
  await decideGroup();
  const former = el(submit);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((cap) => cap !== "acp.linuxWorkspace") }));
  await waitFor(() => missing(submit));
  fireEvent.click(former);
  missing(groupContents);
  expect(calls("followTurnWorkspace")).toHaveLength(0);
});

const codePick = "fleet-turn-source-pick";
const sourceConsent = "fleet-turn-source-consent";
const sourceMode = groupPreset + "choose&turnSources=";

async function codeReview(fixture: string) {
  await open(sourceMode.replace("acp-macos", fixture) + "pick");
  expect(el("fleet-turn-source-hint")).toHaveTextContent(".tsx");
  const preview = await verifiedPreview(codePick, groupContents);
  expect(preview).toHaveTextContent("include/size.h");
  expect(preview).toHaveTextContent("pub const SIZE: u32 = 23;");
  expect(el(group + "summary")).toHaveTextContent("2 source files (40 bytes)");
  expect(JSON.stringify(fleet.getState())).not.toContain("pub const SIZE");
  edit();
  expect(el(sourceConsent)).toBeDisabled();
  click(checkOne);
  click(checkTwo);
  click(agree);
  click(reuse);
  click(consent);
  expect(el(send)).toBeDisabled();
  click(sourceConsent);
  expect(el(send)).toBeEnabled();
}

it.each(["acp-text", "acp-linux-workspace", "acp-macos"])("reviews both code excerpts before a single %s send", async (fixture) => {
  await codeReview(fixture);
  edit("Compare the constants");
  for (const box of [checkOne, checkTwo, agree, sourceConsent, reuse, consent]) {
    expect(el(box)).not.toBeChecked();
    click(box);
  }
  el(send).focus();
  click(send);
  const modal = await screen.findByTestId("confirm-dialog-message");
  expect(modal).toHaveTextContent("No execution permission is granted.");
  expect(modal).toHaveTextContent("src/size.rs");
  expect(modal).toHaveTextContent("#define SIZE 23");
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(send)).toHaveFocus());
  expect(calls("followTurnSources")).toHaveLength(0);
  click(send);
  const confirm = await screen.findByTestId(submit);
  await act(async () => { fireEvent.click(confirm); fireEvent.click(confirm); });
  expect(await screen.findByTestId(status)).toHaveTextContent("could not be verified");
  const actions = calls("followTurnSources");
  expect(actions).toHaveLength(1);
  expect(calls("followTurnWorkspace")).toHaveLength(0);
  expect(actions[0].action).toMatchObject({ reviewedSources: true, useOriginal: true,
    approval: { kind: "workspace", known: [], added: { files: 2, sources: true, bytes: 40 } } });
  expect(calls("pickTurnSources")[0].action).toEqual({ type: "pickTurnSources", review, known: [] });
  for (const privateValue of ["pub const", "size.rs", "include/size.h", "#define SIZE"]) {
    expect(JSON.stringify(actions)).not.toContain(privateValue);
  }
});

it.each(["missing", "bad", "mixed", "cancel"])("withholds a source preview and returns focus for %s", async (mode) => {
  await open(sourceMode + mode);
  el(codePick).focus();
  click(codePick);
  const result = await screen.findByTestId(file + "status");
  if (mode !== "cancel") expect(result).toHaveTextContent("Source review failed");
  await waitFor(() => expect(el(codePick)).toHaveFocus());
  missing(groupContents);
  missing(sourceConsent);
  expect(calls("dismissTurnFile")).toHaveLength(mode === "cancel" ? 0 : 1);
  expect(calls("followTurnSources")).toHaveLength(0);
});

it("requires a new decision for an earlier source group and rejects stale confirmation after capability loss", async () => {
  await open(sourceMode.replace("turnFile=pick", "turnFile=known") + "prior");
  expect(el(file + "prior")).toHaveTextContent("2 public source files");
  edit();
  click(agree);
  click(reuse);
  click(consent);
  expect(el(send)).toBeDisabled();
  click(sourceConsent);
  click(send);
  const earlier = await screen.findByTestId(submit);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((cap) => cap !== "acp.turnSources") }));
  await waitFor(() => missing(submit));
  fireEvent.click(earlier);
  missing(sourceConsent);
  expect(calls("followTurnSources")).toHaveLength(0);
  expect(calls("followTurnWorkspace")).toHaveLength(0);
});

it.each(["acp-linux", "acp-text", "acp-macos"])("keeps the %s text peer on single-file disclosure only", async (mode) => {
  await open(mode + "&original=1&turnFile=pick&turnSeries=1&turnWorkspace=choose&turnJsonl=pick&turnNdjson=pick&turnTsv=pick&turnRecords=pick&turnTables=pick&turnSources=pick");
  expect(el(pick)).toBeEnabled();
  for (const key of ["batch", "source", "table", "record", "tsv", "jsonl", "ndjson"]) missing("fleet-turn-" + key + "-pick");
  for (const cap of ["workspaceSnapshot", "turnWorkspace", "turnSources", "turnTables", "turnRecords", "turnTsv", "turnJsonl", "turnNdjson"]) {
    expect(fleet.getState().capabilities).not.toContain("acp." + cap);
  }
  await select();
  expect(calls("pickTurnFile")).toHaveLength(1);
  expect(calls("pickTurnWorkspace")).toHaveLength(0);
});
