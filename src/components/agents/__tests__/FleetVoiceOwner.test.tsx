import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { type AiConfig, useAiStore as ai } from "../../../stores/aiStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeApplication } from "../../../stubs/commands/application";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetLocalVoice } from "../FleetLocalVoice";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const id = (name: string) => screen.getByTestId("fleet-voice-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-voice-" + name)).toBeNull();
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_local_voice" ? [args.request] : []);
const calls = () => requests().map((request) => request.command.type);
const click = async (name: string) => { await act(async () => { fireEvent.click(id(name)); }); };
const confirm = async () => { await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); }); };

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=private-voice&inspectSpeech=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  ai.setState({ ...ai.getInitialState(), config: await invokeApplication<AiConfig>("get_ai_config") }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  fleet.getState().setSettingsOpen(true);
  render(<AppDialogProvider><FleetLocalVoice generation={fleet.getState().generation} disabled={false} /></AppDialogProvider>);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  setLocale(locale);
  ai.setState(ai.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
});

function interrupt(reason: string) {
  const state = fleet.getState();
  const config = ai.getState().config!;
  if (reason === "Vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else if (reason === "language" || reason === "model" || reason === "AI") {
    ai.setState({ config: reason === "AI" ? { ...config, fully_disabled: true }
      : { ...config, asr: { ...config.asr, ...(reason === "model" ? { active: "whisper-base-q8" } : { language: "zh" }) } } });
    ai.setState({ config });
  } else {
    if (reason === "settings") state.setSettingsOpen(false);
    if (reason === "capability") fleet.setState({ capabilities: [] });
    if (reason === "window") fleet.setState({ windowLabel: "other" });
    if (reason === "generation") fleet.setState({ generation: "other" });
    if (reason === "subscription") fleet.setState({ subscriptionId: "other" });
    if (reason === "refresh") fleet.setState({ loading: true });
    if (reason === "connection") fleet.setState({ connected: false });
    fleet.setState(state, true);
  }
}

function delay(step: string) {
  let finish: (() => void) | undefined;
  const release = new Promise<void>((resolve) => { finish = resolve; });
  let blocked = false;
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args);
    if (!blocked && cmd === "orchestration_local_voice" && args.request.command.type === step) {
      blocked = true;
      await release;
    }
    return result;
  });
  return () => { expect(blocked).toBe(true); finish!(); };
}

it.each(["Vault", "subscription", "capability", "model", "language", "AI", "generation", "refresh",
  "window", "connection", "settings"])("R2738 withdraws the WAV decision after transient %s loss", async (reason) => {
  await click("choose");
  const confirmButton = screen.getByTestId("confirm-dialog-confirm");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Brief.wav");
  await act(async () => { interrupt(reason); confirmButton.click(); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls()).toEqual(["choose", "clear"]);
  const [opened, cleared] = requests();
  expect(cleared).toEqual({ ...opened, command: { type: "clear", review: expect.any(String) } });
  absent("result");
  expect(id("choose")).toBeEnabled();
});

it.each(["choose", "inspectModel", "transcribe", "reveal", "check"])("R2739 suppresses a late %s response after subscription loss", async (step) => {
  const release = delay(step);
  if (step === "inspectModel") await click("inspect");
  else {
    await click("choose");
    if (step !== "choose") await confirm();
  }
  expect(calls().at(-1)).toBe(step);
  await act(async () => { interrupt("subscription"); release(); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  absent("model");
  absent("result");
  const after = calls().slice(calls().indexOf(step) + 1);
  expect(after).toEqual(step === "choose" ? ["clear", "clear"] : ["clear"]);
  expect(new Set(requests().map((r) => r.context)).size).toBe(1);
  expect(new Set(requests().map((r) => r.subscriptionId))).toEqual(new Set([fleet.getState().subscriptionId]));
  expect(document.body).not.toHaveTextContent("Brief.wav");
  expect(document.body).not.toHaveTextContent("Friday");
  expect(id("choose")).toBeEnabled();
});

it("R2740 dismisses the visible transcript immediately and requires a separate review", async () => {
  await click("choose");
  await confirm();
  expect(id("text")).toHaveTextContent("A quiet library.");
  act(() => interrupt("Vault"));
  absent("text");
  expect(id("notice")).toHaveTextContent("This voice review closed");
  expect(calls().at(-1)).toBe("clear");
  const original = requests()[0].context;
  await click("choose");
  expect(requests().at(-1).context).not.toBe(original);
  absent("text");
  await confirm();
  expect(id("text")).toHaveTextContent("Friday");
  expect(calls().filter((name) => name === "transcribe")).toHaveLength(2);
});

it("R2740 keeps a model receipt for unrelated changes and removes it on a transient ASR change", async () => {
  await click("inspect");
  expect(id("outcome")).toHaveTextContent("matched the catalog");
  act(() => {
    setLocale("zh-CN");
    fleet.setState({ searchQuery: "other" });
    ai.setState({ config: structuredClone(ai.getState().config) });
  });
  expect(id("outcome")).toHaveTextContent("符合目录记录");
  expect(calls()).toEqual(["inspectModel"]);
  act(() => interrupt("language"));
  absent("outcome");
  expect(id("notice")).toHaveTextContent("本次语音复核已关闭");
  expect(calls()).toEqual(["inspectModel", "clear"]);
  expect(id("inspect")).toBeEnabled();
});
