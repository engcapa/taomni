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
