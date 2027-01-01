import moduleManifest from "../../../../src-tauri/plugins/ai-voice-local/module.json";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import {
  chooseWave, clearVoice, transcribeWave, verifyVoice, type VoiceChoice,
} from "../../../lib/orchestration/localVoice";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=private-voice";
const id = (key: string) => screen.getByTestId("fleet-voice-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-voice-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-voice-" + key);
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_voice").map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);
const owner = { context: crypto.randomUUID(), generation: "g", subscriptionId: "sub" };
const choice = (): VoiceChoice => ({
  context: owner.context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 100000,
  name: "Brief.wav", bytes: 96044, samples: 48000, model: "whisper-base",
  language: "en", digest: "b".repeat(64), moduleVersion: "0.1.1",
});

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
async function review() {
  id("choose").focus();
  click("choose");
  const text = await screen.findByTestId("confirm-dialog-message");
  for (const hint of ["Brief.wav", "3.000 s", "48000", "96044", "whisper-base", moduleManifest.version, "b".repeat(64)]) {
    expect(text).toHaveTextContent(hint);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
async function complete() {
  await review();
  confirm();
  await shown("result");
}

it("keeps approval local to one WAV and requests the ready result exactly once without exposing it in global state", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("16 kHz mono PCM16");
  await review();
  expect(calls()).toEqual(["choose"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await shown("notice")).toHaveTextContent("Review cancelled");
  expect(calls()).toEqual(["choose", "clear"]);
  await waitFor(() => expect(id("choose")).toHaveFocus());
  await complete();
  expect(calls().slice(2)).toEqual(["choose", "transcribe", "reveal", "check"]);
  const sent = requests().slice(2);
  expect(new Set(sent.map((r) => r.context)).size).toBe(1);
  expect(new Set(sent.map((r) => r.subscriptionId)).size).toBe(1);
  expect(sent[1].command).toEqual({ type: "transcribe", confirmed: true, acknowledgeLocal: true, review: expect.any(String) });
  for (const secret of ["Brief.wav", "library", "whisper-base", "Friday", "b".repeat(64)]) {
    expect(JSON.stringify(requests())).not.toContain(secret);
    expect(JSON.stringify(fleet.getState())).not.toContain(secret);
  }
  expect(id("text")).toHaveTextContent("A quiet library.");
  expect(id("text")).toHaveTextContent("Return the book on Friday.");
  expect(id("choose")).toBeDisabled();
  expect(id("clear")).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(id("result")).toHaveTextContent("识别与过滤可能遗漏敏感内容");
  expect(id("scope")).toHaveTextContent("不调用麦克风");
  click("clear");
  expect(calls().at(-1)).toBe("clear");
  expect(absent("result")).toBeNull();
  expect(id("choose")).toHaveFocus();
});

it("cancels a busy decoder, ignores any late result and allows a separate fresh decision", async () => {
  await open("&holdVoice=1");
  await review();
  confirm();
  await waitFor(() => expect(calls().at(-1)).toBe("transcribe"));
  expect(id("stop")).toHaveFocus();
  expect(id("progress")).toHaveTextContent("recognizing speech");
  click("stop");
  expect(id("notice")).toHaveTextContent("Review cancelled");
  expect(id("choose")).toHaveFocus();
  expect(calls()).toEqual(["choose", "transcribe", "clear"]);
  await complete();
  expect(id("text")).toHaveTextContent("Return the book on Friday.");
  expect(calls().filter((op) => op === "reveal")).toHaveLength(1);
});

it("dismisses the system picker without creating an approval or disclosing data", async () => {
  await open("&cancelPicker=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("Review cancelled");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls()).toEqual(["choose", "clear"]);
});

it("does not offer cloud fallback when the local model is missing", async () => {
  await open("&modelMissing=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent("Private transcription unavailable");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("text")).toBeNull();
  expect(calls()).toEqual(["choose", "clear"]);
});

it("discards unsafe text even after a ready message and never stores it", async () => {
  await open("&unsafe=1");
  await review();
  confirm();
  expect(await shown("notice")).toHaveTextContent("sensitive results are withheld");
  expect(absent("result")).toBeNull();
  expect(document.body).not.toHaveTextContent("sample@example.invalid");
  expect(calls()).toEqual(["choose", "transcribe", "reveal", "clear"]);
});

it("an original input mismatch prevents reveal and needs an entirely new selection", async () => {
  await open("&changed=1");
  await review();
  confirm();
  expect(await shown("notice")).toHaveTextContent("Private transcription unavailable");
  expect(calls()).toEqual(["choose", "transcribe", "clear"]);
  expect(absent("result")).toBeNull();
  expect(id("choose")).toBeEnabled();
});

it("module and Vault changes withdraw the display while unrelated registry changes leave it alone", async () => {
  await open();
  await complete();
  const subscriptionId = fleet.getState().subscriptionId;
  const subscriptions = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;
  const before = subscriptions();
  await act(async () => signalPluginRegistryChanged("mail"));
  expect(id("text")).toHaveTextContent("A quiet library");
  expect(fleet.getState().subscriptionId).toBe(subscriptionId);
  expect(subscriptions()).toBe(before);
  expect(calls()).not.toContain("clear");
  act(() => signalPluginRegistryChanged("ai-voice-local"));
  await waitFor(() => expect(absent("result")).toBeNull());
  expect(calls().at(-1)).toBe("clear");
  await shown("choose");
  await complete();
  act(() => vault.setState({ state: "locked" }));
  expect(absent("choose")).toBeNull();
  expect(absent("text")).toBeNull();
  expect(calls().at(-1)).toBe("clear");
});

it("does not restore a withdrawn module from a stale registry reply or another subscription", async () => {
  await open();
  const { generation, subscriptionId } = fleet.getState();
  const result = { generation, subscriptionId, module: "ai-voice-local", enabled: true, draft: false, calendar: false };
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  act(() => signalPluginRegistryChanged("ai-voice-local"));
  expect(absent("choose")).toBeNull();
  invoke.mockResolvedValueOnce({ ...result, enabled: false });
  await act(async () => signalPluginRegistryChanged("ai-voice-local"));
  await act(async () => resolve(result));
  expect(absent("choose")).toBeNull();
  for (const patch of [{ subscriptionId: "another" }, { module: "mail" }, { draft: true }, { extra: 1 }]) {
    invoke.mockResolvedValueOnce({ ...result, ...patch });
    await act(async () => signalPluginRegistryChanged("ai-voice-local"));
    expect(absent("choose")).toBeNull();
  }
  await act(async () => signalPluginRegistryChanged("ai-voice-local"));
  expect(await shown("choose")).toBeEnabled();
});

it("subscription replacement cancels an open decision and raw capabilities cannot grant personal audio access", async () => {
  await open();
  await review();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls()).toEqual(["choose", "clear"]);
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, personalVoice: true };
  expect(localCapabilities(["voice.ownerTranscribe"], "other", settings)).not.toContain("voice.ownerTranscribe");
  expect(localCapabilities(["voice.ownerTranscribe"], "main", { ...settings, personalVoice: false })).not.toContain("voice.ownerTranscribe");
  expect(localCapabilities([], "main", settings)).toContain("voice.ownerTranscribe");
});

it("accepts a file review from the reviewed module manifest", async () => {
  const item = { ...choice(), moduleVersion: moduleManifest.version };
  invoke.mockResolvedValueOnce(item);
  await expect(chooseWave(owner)).resolves.toEqual(item);
});

it("rejects changed file receipts and unknown names, durations, fields, models and language routes", async () => {
  const item = choice();
  for (const patch of [
    { context: crypto.randomUUID() }, { path: "private" }, { review: "raw" }, { digest: "b".repeat(63) },
    { name: "folder/file.wav" }, { name: "File.ogg" }, { name: "a\u202e.wav" }, { bytes: 96045 },
    { samples: 3999, bytes: 8042 }, { samples: 480001, bytes: 960046 }, { language: "voice" },
    { moduleVersion: "0.1.0" }, { moduleVersion: "0.1.2" }, { moduleVersion: "0.1.1+unreviewed" }, { model: "local-auto" }, { expiresAtMs: Date.now() - 10 },
  ]) {
    invoke.mockResolvedValueOnce({ ...item, ...patch });
    await expect(chooseWave(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ context: item.context, cleared: true, text: "extra" });
  await expect(clearVoice(owner, item.review)).rejects.toThrow();
});

it("rejects stale or widened readiness and filters overlong or private output before returning any transcript", async () => {
  const item = choice();
  const binding = { context: item.context, review: item.review, expiresAtMs: item.expiresAtMs };
  const ready = { ...binding, ready: true };
  const visible = { ...binding, current: true, visible: true };
  const handle = new AbortController();
  for (const patch of [{ text: "early" }, { review: crypto.randomUUID() }, { ready: false }, { expiresAtMs: item.expiresAtMs - 1 }]) {
    invoke.mockResolvedValueOnce({ ...ready, ...patch });
    await expect(transcribeWave(owner, item, handle.signal)).rejects.toThrow();
  }
  for (const text of ["a＠b", "api-key 123", "验证码", "１２３４５６", "<b>", "bad\u200btext", "x".repeat(1025), "z\n".repeat(33)]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...visible, text });
    await expect(transcribeWave(owner, item, handle.signal)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...visible, current: false });
  await expect(verifyVoice(owner, item, true)).rejects.toThrow();
  handle.abort();
  const count = calls().length;
  await expect(transcribeWave(owner, item, handle.signal)).rejects.toThrow();
  expect(calls()).toHaveLength(count);
});
