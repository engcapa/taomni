import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { storage, type StorageStatus } from "../../../lib/storage";
import { StorageDetails, StorageProgress } from "./StorageDetails";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function fixture(): StorageStatus {
  return {
    connections: [{ id: "a", account: "Alice", label: "A", registered: true },
      { id: "b", account: "Bob", label: "B", registered: true }],
    spaces: [{ connection: "b", id: "f", protection: "encrypted", folder: "original", available: true, automatic: true }],
    datasets: [{ connection: "a", id: "n", kind: "notes", available: true, confirmed: true, automatic: true }],
    active: { background: true, id: "job", purpose: "probe", sourceId: "n", done: 0, total: null, phase: "connecting" },
    health: {
      n: { error: null, heads: [], pending: 0, conflicts: 0, checkedAt: 1700000000000 },
      f: { error: "NETWORK", heads: [], pending: 1, conflicts: 1, checkedAt: 1700000000100,
        lastSyncedAt: 1600000000000, linkErrors: { doc: "LINK_MISSING" } },
    },
    proxy: {} as StorageStatus["proxy"],
  };
}

it("keeps probes out of Settings while retaining timestamps, all problems and original navigation targets in details", async () => {
  setLocale("en");
  const status = fixture();
  vi.spyOn(storage, "status").mockResolvedValue(status);
  const onTarget = vi.fn();
  render(<><StorageDetails status={status} connection="a" onTarget={onTarget} />
    <StorageProgress active={status.active} onError={vi.fn()} /></>);
  expect(screen.getByTestId("storage-summary")).toHaveTextContent("Up to date");
  expect(screen.queryByText(/Last check/)).toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();
  const trigger = screen.getByTestId("storage-details");
  fireEvent.click(trigger);
  const dialog = await screen.findByTestId("storage-details-dialog");
  expect(dialog).toHaveTextContent("Checking Drive");
  expect(dialog).toHaveTextContent("No record yet");
  expect(dialog).toHaveTextContent(new Date(1600000000000).toLocaleString());
  expect(dialog).toHaveTextContent("Sync conflict");
  expect(dialog).toHaveTextContent("Bob");
  expect(dialog).toHaveTextContent("Cannot reach Feishu");
  expect(dialog).toHaveTextContent("The linked file is missing");
  expect(screen.queryByTestId("storage-cancel")).toBeNull();
  fireEvent.click(within(dialog).getAllByText("Manage project")[1]);
  expect(onTarget).toHaveBeenCalledWith("b", "f");
  expect(screen.queryByTestId("storage-details-dialog")).toBeNull();
});

it("shows unknown and known totals, cancels the reported job only and restores progress on reopen", async () => {
  setLocale("en");
  const task = { ...fixture().active!, purpose: "transfer" as const, done: 50, phase: "downloading" };
  const cancel = vi.spyOn(storage, "cancel").mockRejectedValueOnce("STALE_BASE").mockResolvedValue();
  const onError = vi.fn();
  const view = render(<StorageProgress active={task} onError={onError} />);
  expect(screen.getByRole("progressbar")).not.toHaveAttribute("value");
  expect(screen.getByTestId("storage-progress")).toHaveTextContent("50 B");
  fireEvent.click(screen.getByTestId("storage-cancel"));
  await waitFor(() => expect(onError).toHaveBeenCalledWith("STALE_BASE"));
  expect(cancel).toHaveBeenCalledWith("job");
  view.unmount();
  const next = { ...task, id: "new", total: 200 };
  render(<StorageProgress active={next} onError={onError} />);
  expect(screen.getByRole("progressbar")).toHaveAttribute("value", "50");
  expect(screen.getByTestId("storage-progress")).toHaveTextContent("50 B / 200 B · 25%");
  fireEvent.click(screen.getByTestId("storage-cancel"));
  expect(cancel).toHaveBeenLastCalledWith("new");
  expect(screen.getByTestId("storage-cancel")).toBeDisabled();
});

it("keeps legacy tasks cancellable from details without treating zero bytes as a probe", async () => {
  const status = fixture();
  status.active!.purpose = undefined;
  vi.spyOn(storage, "status").mockResolvedValue(status);
  const cancel = vi.spyOn(storage, "cancel").mockResolvedValue();
  render(<StorageDetails status={status} connection="a" onTarget={vi.fn()} />);
  fireEvent.click(screen.getByTestId("storage-details"));
  fireEvent.click(await screen.findByTestId("storage-cancel"));
  expect(cancel).toHaveBeenCalledWith("job");
});
