import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  cancelFile, decideFile, listModelFiles, prepareFile, validInventory,
  type ModelInventory,
} from "../../../lib/orchestration/modelArtifacts";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const command = "orchestration_model_artifacts";
const id = (key: string) => screen.getByTestId("fleet-files-" + key);
const click = (key: string) => fireEvent.click(id(key));
const actions = () => invoke.mock.calls.filter(([name]) => name === command)
  .map(([, args]) => args.request.action).filter((a) => a.type !== "list");
const choose = (value: string) => fireEvent.change(id("choice"), { target: { value } });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=model-files");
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
  setLocale(locale);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-files-choice");
  expect(actions()).toEqual([]);
}

async function review(button: string) {
  id(button).focus();
  click(button);
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("SHA-256");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  return message;
}

async function decide(answer: boolean) {
  fireEvent.click(screen.getByTestId("confirm-dialog-" + (answer ? "confirm" : "cancel")));
  await waitFor(() => expect(id("choice")).toBeEnabled());
}

it("restores byte counts, rejects credential input and binds a cancelled decision to the reviewed proxy", async () => {
  await open();
  expect(id("bytes")).toHaveTextContent("63944668 / 639446688 bytes received · 9%");
  expect(id("route-app")).toBeChecked();
  expect(id("start")).toHaveTextContent("Resume");
  click("route-manual");
  fireEvent.change(id("route-manual-url"), { target: { value: "http://user@proxy.invalid:80" } });
  expect(id("start")).toBeDisabled();
  fireEvent.change(id("route-manual-url"), { target: { value: "socks5h://127.0.0.1:1080" } });
  expect(await review("start")).toHaveTextContent("socks5h://127.0.0.1:1080");
  await decide(false);
  expect(actions()).toEqual([
    { type: "prepare", operation: "download", modelId: "qwen3-0-6b-q8-0", route: { mode: "custom", url: "socks5h://127.0.0.1:1080" } },
    { type: "decide", operation: "download", modelId: "qwen3-0-6b-q8-0", confirmed: false, reviewId: expect.any(String) },
  ]);
  expect(JSON.stringify(actions())).not.toContain("user@");
  expect(id("choice")).toHaveFocus();
  expect(id("notice")).toHaveTextContent("Review cancelled");
  expect(id("phase")).toHaveTextContent("Partial file");
});

it("keeps one job across settings changes, stops the exact job and shows a verified restart", async () => {
  await open();
  click("route-direct");
  await review("start");
  await decide(true);
  expect(id("phase")).toHaveTextContent("Downloading");
  expect(id("progress")).toHaveAttribute("aria-valuenow", "127889338");
  expect(screen.queryByTestId("fleet-files-start")).toBeNull();
  fireEvent.keyDown(id("choice"), { key: "Escape" });
  expect(await screen.findByTestId("fleet-files-activity")).toHaveTextContent("127889338");
  click("view");
  await screen.findByTestId("fleet-files-stop");
  expect(actions()).toHaveLength(2);
  click("stop");
  await waitFor(() => expect(id("phase")).toHaveTextContent("Cancelled"));
  expect(actions().at(-1)).toEqual({ type: "cancel", modelId: "qwen3-0-6b-q8-0", jobId: actions()[1].reviewId });
  expect(id("route-direct")).toBeChecked();
  await review("start");
  await decide(true);
  expect(id("restart")).toHaveTextContent("restarted from zero");
  await waitFor(() => expect(id("phase")).toHaveTextContent("Checking SHA-256"), { timeout: 3500 });
  await waitFor(() => expect(id("phase")).toHaveTextContent("File verified"), { timeout: 3500 });
  expect(id("bytes")).toHaveTextContent("100%");
  expect(id("verify")).toBeEnabled();
  expect(actions().at(-1).reviewId).not.toBe(actions()[1].reviewId);
}, 16000);

it("checks an existing file offline, refuses unconfirmed cleanup and shows range failure for a different model", async () => {
  await open();
  choose("qwen3-1-7b-q8-0");
  expect(id("phase")).toHaveTextContent("verification required");
  expect(await review("verify")).toHaveTextContent("will not contact a server");
  await decide(true);
  expect(id("phase")).toHaveTextContent("File verified");
  expect(actions()[0]).not.toHaveProperty("route");
  await review("remove");
  await decide(false);
  expect(id("phase")).toHaveTextContent("File verified");
  expect(await review("remove")).toHaveTextContent("Permanently remove");
  await decide(true);
  expect(id("phase")).toHaveTextContent("Not downloaded");
  expect(id("notice")).toHaveTextContent("selected copy was removed");
  choose("qwen3-4b-q4-k-m");
  await review("start");
  await decide(true);
  expect(id("problem")).toHaveTextContent("inconsistent length or range");
  expect(id("bytes")).toHaveTextContent("0 / 2497280256");
  expect(id("start")).toBeEnabled();
});

it("withdraws pending approval and clears model details when the Vault begins locking", async () => {
  await open();
  await review("remove");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-files-panel")).toBeNull();
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(actions().at(-1)).toMatchObject({ type: "decide", operation: "remove", confirmed: false });
});

it("keeps actionable proxy errors until manual refresh without retrying a mutation", async () => {
  await open();
  invoke.mockImplementation(async (name, args) => {
    if (name === command && args.request.action.type === "prepare") throw "orch.error.proxyUnavailable";
    return invokeOrchestration(name, args);
  });
  click("start");
  expect(await screen.findByTestId("fleet-files-error")).toHaveTextContent("proxy is unavailable");
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(id("start")).toBeDisabled();
  click("refresh");
  await waitFor(() => expect(id("start")).toBeEnabled());
  expect(actions()).toHaveLength(1);
});

it("refuses unrelated pins, extra paths, stale routes, copied job IDs and fabricated ready states", async () => {
  await open();
  const generation = fleet.getState().generation!;
  const snapshot = await listModelFiles(generation);
  expect(validInventory(snapshot, generation)).toBe(true);
  const invalid = (mutate: (view: ModelInventory) => void) => {
    const candidate = structuredClone(snapshot);
    mutate(candidate);
    expect(validInventory(candidate, generation)).toBe(false);
  };
  invalid((v) => { v.items[0].model.sha256 = "0".repeat(64); });
  invalid((v) => { v.items[0].model.filename = "other"; });
  invalid((v) => { Object.assign(v.items[0], { path: "/data" }); });
  invalid((v) => { v.items[0].receivedBytes = -1; });
  invalid((v) => { Object.assign(v.items[0], { phase: "ready", jobId: crypto.randomUUID() }); });
  invalid((v) => { v.route = { mode: "custom", url: "http://me@proxy.invalid" }; });
  invalid((v) => { v.items.reverse(); });
  invalid((v) => { v.generation = "old"; });
  invalid((v) => {
    const jobId = crypto.randomUUID();
    for (const item of v.items) Object.assign(item, { phase: "downloading", jobId });
  });
  const row = snapshot.items[0];
  const plan = await prepareFile(generation, row, "download", { mode: "direct" });
  invoke.mockResolvedValueOnce({ ...plan, route: { mode: "settings" } });
  await expect(prepareFile(generation, row, "download", { mode: "direct" })).rejects.toThrow();
  invoke.mockResolvedValueOnce(snapshot);
  await expect(decideFile(plan, true)).rejects.toThrow();
  await expect(cancelFile(generation, row)).rejects.toThrow();
  await expect(decideFile({ ...plan, expiresAtMs: 1 }, true)).rejects.toThrow();
});

it("keeps the user's new settings focus when a cancelled file decision resolves late", async () => {
  await open();
  await review("start");
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (name, args) => {
    if (name === command && args.request.action.type === "decide") await pending;
    return invokeOrchestration(name, args);
  });
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(actions().at(-1)).toMatchObject({ type: "decide", confirmed: false }));
  expect(id("choice")).toBeDisabled();
  const slots = screen.getByTestId("fleet-settings-slots-input");
  slots.focus();
  expect(slots).toHaveFocus();
  await act(async () => { release(); });
  await waitFor(() => expect(id("notice")).toHaveTextContent("Review cancelled"));
  expect(id("choice")).toBeEnabled();
  expect(slots).toHaveFocus();
  expect(actions()).toHaveLength(2);
});
