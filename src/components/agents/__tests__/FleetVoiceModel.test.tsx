import moduleManifest from "../../../../src-tauri/plugins/ai-voice-local/module.json";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { inspectVoiceModel, voiceWeights, type VoiceModelReport } from "../../../lib/orchestration/localVoice";
import { useAiStore as ai } from "../../../stores/aiStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeApplication } from "../../../stubs/commands/application";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const initial = location.href;
const locale = getLocale();
const item = (k: string) => screen.getByTestId("fleet-voice-" + k);
const find = (k: string) => screen.findByTestId("fleet-voice-" + k);
const absent = (k: string) => expect(screen.queryByTestId("fleet-voice-" + k)).toBeNull();
const click = (k: string) => fireEvent.click(item(k));
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_voice")
  .map(([, args]) => args.request);
const steps = () => calls().map((v) => v.command);
const command = { type: "inspectModel", confirmed: true };

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  ai.setState(ai.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", initial);
  ai.setState(ai.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open(query = "") {
  history.replaceState({}, "", "/?fleetFixture=private-voice&inspectSpeech=1" + query);
  ai.setState({ config: await invokeApplication("get_ai_config") });
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await find("inspect");
  expect(calls()).toEqual([]);
}

it.each(["whisper-base", "whisper-base-q8"] as const)("reports the selected %s metadata without an audio request", async (model) => {
  await open(model.endsWith("q8") ? "&smallBase=1" : "");
  const [size, digest] = voiceWeights[model];
  item("inspect").focus();
  click("inspect");
  expect(await find("outcome")).toHaveTextContent("matched the catalog");
  expect(item("model")).toHaveTextContent(model);
  expect(item("model")).toHaveTextContent("Catalog size " + size);
  expect(item("expected")).toHaveTextContent(digest);
  expect(item("dismiss")).toHaveFocus();
  expect(item("choose")).toBeDisabled();
  expect(item("inspect")).toBeDisabled();
  absent("result");
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(steps()).toEqual([command]);
  expect(JSON.stringify(calls())).not.toContain(model);
  expect(JSON.stringify(fleet.getState())).not.toContain(digest);
  click("dismiss");
  expect(steps()).toEqual([command, { type: "clear" }]);
  expect(calls()[0].context).toBe(calls()[1].context);
  expect(item("inspect")).toHaveFocus();
  expect(item("choose")).toBeEnabled();
  absent("model");
  click("choose");
  await screen.findByTestId("confirm-dialog-cancel");
  expect(calls()[2].context).not.toBe(calls()[0].context);
  expect(steps()[2]).toEqual({ type: "choose" });
  expect(item("inspect")).toBeDisabled();
});

it.each([
  ["modelMissing", "access rights"],
  ["badModel", "do not match the catalog"],
])("does not confuse %s with a verified copy", async (flag, message) => {
  await open("&" + flag + "=1");
  click("inspect");
  expect(await find("outcome")).toHaveTextContent(message);
  expect(item("outcome")).toHaveAttribute("role", "alert");
  expect(item("expected")).toHaveTextContent("Catalog SHA-256");
  expect(steps()).toEqual([command]);
  absent("result");
});

it.each(["modelLost", "wrongModel"])("returns focus after a %s response without a stale success", async (flag) => {
  await open("&" + flag + "=1");
  click("inspect");
  expect(await find("notice")).toHaveTextContent("Model check unavailable");
  await waitFor(() => expect(item("inspect")).toHaveFocus());
  expect(steps()).toEqual([command, { type: "clear" }]);
  absent("model");
});

it.each(["stop", "vault", "account", "subscription"])("a late model review cannot survive %s", async (reason) => {
  await open();
  let finish!: () => Promise<void>;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = async () => resolve(await invokeOrchestration(cmd, args));
  }));
  click("inspect");
  expect(await find("inspecting")).toHaveTextContent("No audio is read");
  expect(item("stop")).toHaveFocus();
  expect(item("choose")).toBeDisabled();
  if (reason === "stop") click("stop");
  if (reason === "vault") act(() => vault.setState({ requiresUnlock: true }));
  if (reason === "account") act(() => {
    const config = ai.getState().config!;
    ai.setState({ config: { ...config, asr: { ...config.asr, active: "whisper-base-q8" } } });
  });
  if (reason === "subscription") act(() => fleet.setState({ subscriptionId: "replacement" }));
  await act(async () => { await finish(); });
  expect(steps()).toEqual([command, { type: "clear" }]);
  absent("model");
  absent("outcome");
  expect(calls()[0].subscriptionId).toBe(calls()[1].subscriptionId);
  if (reason === "stop") expect(item("inspect")).toHaveFocus();
});

it("expires an observation and offers an independent check without reusing the previous token", async () => {
  await open();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await act(async () => { click("inspect"); });
  expect(item("outcome")).toHaveTextContent("matched the catalog");
  act(() => { vi.advanceTimersByTime(30001); });
  absent("model");
  expect(item("inspect")).toHaveFocus();
  vi.useRealTimers();
  click("inspect");
  await find("outcome");
  expect(steps()).toEqual([command, { type: "clear" }, command]);
  expect(calls()[2].context).not.toBe(calls()[0].context);
});

it("rejects unknown, stale or mixed model receipts", async () => {
  const owner = { context: crypto.randomUUID(), generation: "g", subscriptionId: "s" };
  const [expectedBytes, expectedSha256] = voiceWeights["whisper-base"];
  const report: VoiceModelReport = { context: owner.context, status: "verified", checkedAtMs: Date.now(),
    model: "whisper-base", language: "en", moduleVersion: "0.1.1", expectedBytes, expectedSha256 };
  invoke.mockImplementationOnce(async () => ({
    ...report, moduleVersion: moduleManifest.version, checkedAtMs: Date.now(),
  }));
  await expect(inspectVoiceModel(owner)).resolves.toMatchObject({ moduleVersion: moduleManifest.version });
  for (const changed of [
    { status: "ready" }, { expectedBytes: expectedBytes - 1 }, { language: "cloud" },
    { checkedAtMs: Date.now() - 10000 }, { checkedAtMs: Date.now() + 60000 }, { context: crypto.randomUUID() },
    { model: "whisper-base-q8" }, { model: "unknown" },
    { moduleVersion: "0.1.0" }, { moduleVersion: "0.1.2" }, { moduleVersion: "0.1.1+unreviewed" },
    { expectedSha256: "b".repeat(64) }, { review: crypto.randomUUID() }, { text: "payload" }, { path: "/private" },
  ]) {
    invoke.mockImplementationOnce(async () => ({ ...report, checkedAtMs: Date.now(), ...changed }));
    await expect(inspectVoiceModel(owner)).rejects.toThrow();
  }
  expect(steps().every((v) => v.type === "inspectModel")).toBe(true);
});
