import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { storage, type StorageStatus } from "../../lib/storage";
import { publishNotesChange } from "../../lib/notes/notesChanges";
import { MFA_COMMITTED } from "../../lib/storageSignals";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { useVaultStore } from "../../stores/vaultStore";
import { StorageIndicator, summarize } from "./StorageIndicator";

vi.mock("../../lib/settingsNavigation", () => ({ openSettingsSection: vi.fn() }));
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function bound(): StorageStatus {
  return {
    spaces: [], connections: [], active: null, proxy: {} as StorageStatus["proxy"],
    datasets: [
      { id: "n", kind: "notes", available: true, connection: "x", automatic: true },
      { id: "m", kind: "totp", available: true, connection: "x", automatic: false },
    ],
    health: {
      n: { heads: [], pending: 0, conflicts: 0, error: null },
      m: { heads: [], pending: 2, conflicts: 0, error: null },
    },
  };
}

it("prioritizes authorization and conflict warnings across spaces and counts queued work", () => {
  const data = bound();
  data.health!.n.pending = 1;
  const state = () => summarize(data, false);
  expect(state()).toEqual({ label: "statusWaiting", pending: 3 });
  data.health!.n.error = "NETWORK";
  expect(state().label).toBe("statusOffline");
  data.health!.m.error = "CONFLICT";
  expect(state().label).toBe("statusConflict");
  data.health!.n.error = "AUTH_REQUIRED";
  expect(state().label).toBe("statusAuth");
});

it("recovers at startup and reconnect, wakes for enabled owners and releases listeners", async () => {
  const data = bound();
  vi.spyOn(storage, "status").mockResolvedValue(data);
  const wake = vi.spyOn(storage, "wake").mockResolvedValue();
  const view = render(<StorageIndicator />);
  const indicator = await screen.findByTestId("storage-indicator");
  expect(wake).toHaveBeenCalledTimes(1);
  fireEvent.click(indicator);
  expect(openSettingsSection).toHaveBeenCalledWith("central-storage");
  fireEvent(window, new Event(MFA_COMMITTED));
  expect(wake).toHaveBeenCalledTimes(1);
  publishNotesChange("a");
  expect(wake).toHaveBeenCalledTimes(2);
  expect(wake).toHaveBeenLastCalledWith("notes");
  data.datasets![1].automatic = true;
  fireEvent(window, new Event(MFA_COMMITTED));
  expect(wake).toHaveBeenCalledTimes(3);
  expect(wake).toHaveBeenLastCalledWith("totp");
  fireEvent(window, new Event("offline"));
  expect(indicator).toHaveAttribute("data-state", "statusOffline");
  fireEvent(window, new Event("online"));
  await waitFor(() => expect(wake).toHaveBeenCalledTimes(4));
  view.unmount();
  fireEvent(window, new Event(MFA_COMMITTED));
  expect(wake).toHaveBeenCalledTimes(4);
});

it("does not start the worker before a space is bound", async () => {
  const status = vi.spyOn(storage, "status").mockResolvedValue({ ...bound(), datasets: [] });
  const wake = vi.spyOn(storage, "wake").mockResolvedValue();
  render(<StorageIndicator />);
  await waitFor(() => expect(status).toHaveBeenCalled());
  expect(screen.queryByTestId("storage-indicator")).toBeNull();
  expect(wake).not.toHaveBeenCalled();
});

it("schedules an immediate pass on unlock and releases the Vault subscription", async () => {
  const before = useVaultStore.getState();
  useVaultStore.setState({ state: "locked" });
  try {
    vi.spyOn(storage, "status").mockResolvedValue(bound());
    const wake = vi.spyOn(storage, "wake").mockResolvedValue();
    const view = render(<StorageIndicator />);
    await waitFor(() => expect(wake).toHaveBeenCalledTimes(1));
    useVaultStore.setState({ state: "unlocked" });
    await waitFor(() => expect(wake).toHaveBeenCalledTimes(2));
    view.unmount();
    useVaultStore.setState({ state: "locked" });
    useVaultStore.setState({ state: "unlocked" });
    await Promise.resolve();
    expect(wake).toHaveBeenCalledTimes(2);
  } finally {
    useVaultStore.setState(before);
  }
});
