import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const initialLocale = getLocale();
const initialUrl = window.location.href;
const initialVault = localStorage.getItem(VAULT_STORAGE_KEY);
beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  if (initialVault === null) localStorage.removeItem(VAULT_STORAGE_KEY);
  else localStorage.setItem(VAULT_STORAGE_KEY, initialVault);
  setLocale(initialLocale);
  window.history.replaceState({}, "", initialUrl);
});

const prefix = "fleet-task-copy-";
const id = "task-22222222222242229222222222222222";
const runId = "run-11111111111141118111111111111111";
const get = (name: string) => screen.getByTestId(prefix + name);
const present = (name: string) => screen.queryByTestId(prefix + name);
const click = (name: string) => fireEvent.click(get(name));
const result = (text: string) => waitFor(() => expect(get("result")).toHaveTextContent(text), { timeout: 15_000 });
const writes = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_request"
  && args.request.params?.action === "clipboard.write_text").map(([, args]) => args.request);

async function open(mode = "") {
  window.history.replaceState({}, "", "/?fleetFixture=task-copy&outcome=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-" + id, undefined, { timeout: 15_000 }));
  await waitFor(() => expect(get("open")).toBeEnabled(), { timeout: 15_000 });
}

it("reviews only the exact ID, focuses cancel and sends one bound request on explicit confirmation", async () => {
  await open();
  click("open");
  expect(get("cancel")).toHaveFocus();
  expect(get("review")).toHaveTextContent("Other apps may read it");
  expect(get("review")).toHaveTextContent(id);
  fireEvent.keyDown(get("cancel"), { key: "Escape", keyCode: 229 });
  expect(get("cancel")).toHaveFocus();
  fireEvent.keyDown(get("cancel"), { key: "Escape" });
  expect(get("open")).toHaveFocus();
  click("open");
  click("cancel");
  expect(writes()).toEqual([]);
  click("open");
  click("confirm");
  await result("Task ID copied.");
  expect(writes()).toHaveLength(1);
  expect(writes()[0].command).toBe("domain.execute");
  expect(writes()[0].params).toEqual({ action: "clipboard.write_text", text: id, humanConfirmed: true,
    taskReference: { generation: fleet.getState().generation, subscriptionId: fleet.getState().subscriptionId,
      revision: "7", runId, createdAtMs: 100, updatedAtMs: 120, reviewedAtMs: expect.any(Number) } });
  expect(get("open")).toHaveFocus();
});

it("explains ambiguous outcomes in Chinese and never retries or reads back", async () => {
  await open("lost");
  act(() => setLocale("zh-CN"));
  expect(get("open")).toHaveTextContent("复制任务 ID");
  click("open");
  expect(get("review")).toHaveTextContent("其他应用可能读取");
  click("confirm");
  await result("不会自动重试");
  expect(writes()).toHaveLength(1);
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("clipboard.read");
});

it("rejects a click at the exact deadline before the timer fires", async () => {
  await open();
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.now());
  click("open");
  now.mockReturnValue(Date.now() + 60_000);
  click("confirm");
  await result("expired");
  expect(writes()).toHaveLength(0);
});

it("drops review on a transient loss of subscription, selection or vault even within one render", async () => {
  await open();
  const { subscriptionId, selectedTaskId } = fleet.getState();
  for (const change of [
    () => { fleet.setState({ subscriptionId: "other" }); fleet.setState({ subscriptionId }); },
    () => { fleet.setState({ selectedTaskId: null }); fleet.setState({ selectedTaskId }); },
    () => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); },
  ]) {
    click("open");
    act(change);
    expect(present("confirm")).toBeNull();
    expect(get("open")).toBeEnabled();
  }
  click("open");
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  expect(present("open")).toBeNull();
  hidden.mockReturnValue(false);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  expect(present("confirm")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("requires live owner capability, a unique run, unchanged task version and an unlocked vault", async () => {
  await open();
  const { tasks, runs, capabilities } = fleet.getState();
  click("open");
  act(() => fleet.setState({ tasks: tasks.map((row) => ({ ...row, revision: "8" })) }));
  expect(present("confirm")).toBeNull();
  act(() => fleet.setState({ tasks, runs: [...runs, runs[0]] }));
  expect(present("open")).toBeNull();
  act(() => fleet.setState({ runs, capabilities: [] }));
  expect(present("open")).toBeNull();
  act(() => fleet.setState({ capabilities, windowLabel: "detached" }));
  expect(present("open")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main" }));
  click("open");
  act(() => vault.setState({ state: "locked" }));
  expect(present("confirm")).toBeNull();
  expect(present("open")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("serializes writes across review remounts and discards a late receipt", async () => {
  await open();
  let resume!: () => void;
  const barrier = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (args?.request?.params?.action === "clipboard.write_text") await barrier;
    return value;
  });
  click("open");
  click("confirm");
  expect(get("confirm")).toBeDisabled();
  click("confirm");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(get("open")).toBeDisabled();
  await act(async () => { resume(); await barrier; });
  expect(get("open")).toBeEnabled();
  expect(present("result")).toBeNull();
  expect(writes()).toHaveLength(1);
});
