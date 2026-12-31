import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetSettingsModal } from "../FleetSettingsModal";

const invoke = vi.hoisted(() => vi.fn<(name: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

function settings() {
  fleet.getState().setSettingsOpen(true);
  return render(<FleetSettingsModal
    maxConcurrentSlots={fleet.getState().maxConcurrentSlots}
    onSave={fleet.getState().updateMaxSlots}
    onClose={() => fleet.getState().setSettingsOpen(false)}
  />);
}

const input = () => screen.getByTestId("fleet-settings-slots-input");
const change = (value: string) => fireEvent.change(input(), { target: { value } });
const save = () => screen.getByTestId("fleet-settings-save");
const preview = () => screen.getByTestId("fleet-slot-preview");
const reload = () => screen.getByTestId("fleet-slot-reload");
const count = () => invoke.mock.calls.filter(([, args]) =>
  (args?.request as { command?: string } | undefined)?.command === "settings.update").length;

beforeEach(async () => {
  resetOrchestrationStub();
  window.history.replaceState(null, "", "/");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked", securityEpoch: 4, transitionPending: false, requiresUnlock: false });
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
});

afterEach(() => {
  cleanup();
  window.history.replaceState(null, "", "/");
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  vi.clearAllMocks();
});

describe("reviewing a concurrency change", () => {
  it("counts claims that must finish before one can start without ending active work", () => {
    settings();
    expect(preview()).toHaveTextContent("2 in use now");
    expect(preview()).toHaveTextContent("1 more");
    change("1");
    expect(preview()).toHaveTextContent("existing tasks keep running");
    expect(preview()).toHaveTextContent("wait for 2 slots");
    act(() => fleet.setState({ activeSlots: 1 }));
    expect(preview()).toHaveTextContent("wait for one slot");
    change("16");
    expect(preview()).toHaveTextContent("15 more");
    for (const value of ["", "0", "3.5", "1e1", "17"]) {
      change(value);
      expect(save()).toBeDisabled();
      expect(screen.queryByTestId("fleet-slot-preview")).toBeNull();
    }
    expect(count()).toBe(0);
  });

  it("does not save while composing or on a repeat, and shows the bounded value before confirmation", async () => {
    settings();
    change("17");
    fireEvent.keyDown(input(), { key: "Enter", isComposing: true });
    expect(input()).toHaveValue(17);
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input()).toHaveValue(16);
    expect(screen.getByTestId("fleet-slot-clamped")).toHaveTextContent("Adjusted to 16");
    fireEvent.keyDown(input(), { key: "Enter", keyCode: 229 });
    fireEvent.keyDown(input(), { key: "Enter", repeat: true });
    fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
    expect(count()).toBe(0);
    change("-1");
    fireEvent.blur(input());
    expect(input()).toHaveValue(1);
    expect(count()).toBe(0);
    await act(async () => { fireEvent.keyDown(input(), { key: "Enter" }); });
    expect(count()).toBe(1);
    expect(fleet.getState().maxConcurrentSlots).toBe(1);
  });

  it("preserves a rejected draft, reloads the competing edit explicitly and retries against that review", async () => {
    window.history.replaceState(null, "", "/?fleetFixture=slot-review");
    settings();
    change("1");
    await act(async () => { fireEvent.click(save()); });
    expect(save()).toBeDisabled();
    expect(input()).toHaveValue(1);
    expect(reload()).toHaveFocus();
    expect(count()).toBe(1);
    await act(async () => { fireEvent.click(reload()); });
    expect(input()).toHaveValue(5);
    expect(input()).toHaveFocus();
    expect(count()).toBe(1);
    change("2");
    await act(async () => { fireEvent.click(save()); });
    expect(count()).toBe(2);
    expect(fleet.getState()).toMatchObject({ maxConcurrentSlots: 2, settingsOpen: false });
    expect(fleet.getState().slotReview?.maxConcurrentSlots).toBe(2);
  });

  it("blocks an earlier review even if a replacement has the same limit", () => {
    settings();
    change("1");
    const original = fleet.getState().slotReview!;
    act(() => fleet.setState({ slotReview: { ...original, revision: "34" } }));
    expect(screen.getByTestId("fleet-slot-warning")).toHaveTextContent("permission");
    expect(save()).toBeDisabled();
    expect(input()).toHaveValue(1);
    expect(count()).toBe(0);
  });

  it("requires an original main writer and the current Vault epoch", () => {
    settings();
    act(() => vault.setState({ transitionPending: true }));
    expect(save()).toBeDisabled();
    expect(screen.queryByTestId("fleet-slot-reload")).toBeNull();
    act(() => vault.setState({ transitionPending: false, securityEpoch: 5 }));
    expect(save()).toBeDisabled();
    act(() => fleet.setState({ windowLabel: "detached" }));
    expect(screen.queryByTestId("fleet-slot-reload")).toBeNull();
    expect(count()).toBe(0);
  });

  it("keeps a malformed reply and a failed reload private and recoverable", async () => {
    settings();
    change("6");
    invoke.mockResolvedValueOnce({ ok: true, result: { maxConcurrentSlots: 7 } });
    await act(async () => { fireEvent.click(save()); });
    expect(input()).toHaveValue(6);
    expect(fleet.getState().maxConcurrentSlots).toBe(3);
    invoke.mockRejectedValueOnce(new Error("/local/private/debug"));
    await act(async () => { fireEvent.click(reload()); });
    expect(screen.getByTestId("fleet-slot-warning")).not.toHaveTextContent("/local");
    expect(input()).toHaveValue(6);
    expect(save()).toBeDisabled();
    await act(async () => { fireEvent.click(reload()); });
    await waitFor(() => expect(input()).toHaveFocus());
    expect(input()).toHaveValue(3);
    expect(save()).toBeEnabled();
  });
});

function delayedReply() {
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const response = await invokeOrchestration(cmd, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return response;
  });
  fleet.getState().setSettingsOpen(true);
  const save = fleet.getState().updateMaxSlots(4);
  return { save, finish: async () => {
    await waitFor(() => expect(finish).toEqual(expect.any(Function)));
    finish();
    return save;
  } };
}

describe("synchronizing settings receipts with subscription changes", () => {
  it("does not double submit or lose an identical event that arrived first", async () => {
    const delayed = delayedReply();
    expect(await fleet.getState().updateMaxSlots(5)).toBe(false);
    await fleet.getState().refresh();
    expect(fleet.getState().maxConcurrentSlots).toBe(4);
    expect(await delayed.finish()).toBe(true);
    expect(count()).toBe(1);
  });

  it.each(["lock", "close", "replace", "disconnect", "window"])("drops a late reply after %s", async (reason) => {
    const delayed = delayedReply();
    if (reason === "lock") vault.setState({ securityEpoch: 6 });
    if (reason === "close") {
      fleet.getState().setSettingsOpen(false);
      fleet.getState().setSettingsOpen(true);
    }
    if (reason === "disconnect") fleet.setState({ connected: false });
    if (reason === "window") fleet.setState({ windowLabel: "other" });
    if (reason === "replace") {
      const slotReview = { ...fleet.getState().slotReview!, revision: "59", maxConcurrentSlots: 2 };
      fleet.setState({ slotReview, maxConcurrentSlots: 2 });
    }
    expect(await delayed.finish()).toBe(false);
    expect(fleet.getState().maxConcurrentSlots).toBe(reason === "replace" ? 2 : 3);
    expect(fleet.getState().pendingSlotRequest).toBeNull();
    expect(fleet.getState().settingsOpen).toBe(true);
  });

  it("retains a newer acknowledged limit without skipping unrelated earlier events", async () => {
    const previous = await invokeOrchestration("orchestration_subscribe");
    const watermark = fleet.getState().watermarkSeq;
    expect(await fleet.getState().updateMaxSlots(8)).toBe(true);
    invoke.mockResolvedValueOnce(previous);
    await fleet.getState().refresh();
    expect(fleet.getState().maxConcurrentSlots).toBe(8);
    expect(fleet.getState().watermarkSeq).toBe(watermark);
    await fleet.getState().refresh();
    expect(fleet.getState().slotReview?.maxConcurrentSlots).toBe(8);
    expect(fleet.getState().slotReceiptSeq).toBeNull();
  });
});
