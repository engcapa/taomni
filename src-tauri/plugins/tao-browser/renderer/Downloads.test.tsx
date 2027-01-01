import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Downloads, type DownloadService } from "./Downloads";

afterEach(cleanup);

it("subscribes to one native owner, preserves unknown lengths and sends versioned commands", async () => {
  let update!: Parameters<DownloadService["watch"]>[1];
  const stop = vi.fn();
  const service: DownloadService = {
    watch: (_, notify) => { update = notify; return stop; },
    control: vi.fn().mockResolvedValue(undefined),
  };
  const owner = { identityId: "main", hostInstance: "native" };
  const task = { id: "t", revision: 4, phase: "receiving" as const, name: "report.pdf", received: 25,
    resumable: true, restartRequired: false };
  const view = render(<Downloads {...owner} t={(en) => en} service={service} showCompleted={false} />);
  act(() => update({ ...owner, identityId: "other", sequence: 100, tasks: [task] }));
  expect(screen.queryByText("report.pdf")).toBeNull();
  act(() => update({ ...owner, sequence: 1, tasks: [task] }));
  expect(screen.getByText("25 B")).toBeTruthy();
  expect(screen.getByRole("progressbar").hasAttribute("value")).toBe(false);
  act(() => update({ ...owner, sequence: 2, tasks: [{ ...task, total: 50 }] }));
  expect(screen.getByText(/25 B.*50 B.*50%/)).toBeTruthy();
  await act(async () => fireEvent.click(screen.getByText("Pause")));
  expect(service.control).toHaveBeenCalledExactlyOnceWith({ ...owner, id: "t", revision: 4 }, "pause");
  act(() => update({ ...owner, sequence: 3, tasks: [{ ...task, phase: "published" }] }));
  expect(screen.queryByText("report.pdf")).toBeNull();
  view.unmount();
  expect(stop).toHaveBeenCalledOnce();
  expect(service.control).toHaveBeenCalledTimes(1);
});

it("keeps the exact task version through save confirmation and requires explicit discard", async () => {
  let update!: Parameters<DownloadService["watch"]>[1];
  const service: DownloadService = {
    watch: (_, notify) => { update = notify; return vi.fn(); },
    control: vi.fn().mockResolvedValue(undefined),
  };
  const owner = { identityId: "main", hostInstance: "native" };
  const task = { id: "receipt", revision: 7, phase: "ready" as const, name: "https://example.org", received: 95,
    resumable: false, restartRequired: false };
  render(<Downloads {...owner} t={(en) => en} service={service} showCompleted />);
  act(() => update({ ...owner, sequence: 1, tasks: [task] }));
  fireEvent.click(screen.getByTestId("bv2-transfer-save"));
  expect(screen.getByTestId("confirm-dialog-message").textContent).toContain("Existing files are preserved");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(service.control).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("bv2-transfer-save"));
  act(() => update({ ...owner, sequence: 2, tasks: [{ ...task, revision: 8 }] }));
  await act(async () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm")));
  expect(service.control).toHaveBeenCalledExactlyOnceWith({ ...owner, id: task.id, revision: 7 }, "save");
  act(() => update({ ...owner, sequence: 3, tasks: [
    { ...task, phase: "failed", revision: 9, restartRequired: true },
  ] }));
  expect(screen.queryByTestId("bv2-transfer-resume")).toBeNull();
  expect(screen.queryByTestId("bv2-transfer-cancel")).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-transfer-restart"));
  expect(service.control).toHaveBeenCalledTimes(1);
  await act(async () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm")));
  expect(service.control).toHaveBeenLastCalledWith({ ...owner, id: task.id, revision: 9 }, "restart");
});

it("drops stale progress after a failed snapshot and retries with a new subscription", () => {
  const subscriptions: Parameters<DownloadService["watch"]>[1][] = [];
  const service: DownloadService = {
    watch: (_, notify) => { subscriptions.push(notify); return vi.fn(); },
    control: vi.fn(),
  };
  const owner = { identityId: "main", hostInstance: "native" };
  render(<Downloads {...owner} t={(en) => en} service={service} showCompleted />);
  act(() => subscriptions[0]({ ...owner, sequence: 6, tasks: [] }));
  act(() => subscriptions[0]({ ...owner, sequence: 5, tasks: [] }));
  expect(screen.getByRole("alert").textContent).toContain("unavailable");
  fireEvent.click(screen.getByText("Retry"));
  act(() => subscriptions[0]({ ...owner, sequence: 7, tasks: [] }));
  expect(screen.getByRole("status").textContent).toContain("Reading");
  act(() => subscriptions[1]({ ...owner, sequence: 1, tasks: [] }));
  expect(screen.getByText("No downloads to show.")).toBeTruthy();
});
