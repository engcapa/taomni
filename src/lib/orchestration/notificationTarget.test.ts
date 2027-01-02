import { afterEach, expect, it, vi } from "vitest";
import { orchestrationListenEvents } from "./ipc";

const { listen, label } = vi.hoisted(() => ({ listen: vi.fn(), label: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("../windowLabel", () => ({ currentWindowLabel: label }));
vi.mock("../../stores/appStore", () => ({ useAppStore: {} }));

afterEach(() => vi.resetAllMocks());

it.each(["main", "fleet-other"])("binds invalidations and lag signals to window %s", async (owner) => {
  label.mockReturnValue(owner);
  const release = vi.fn();
  listen.mockResolvedValue(release);
  const notify = vi.fn();
  const cleanup = await orchestrationListenEvents(notify);
  expect(listen).toHaveBeenCalledWith("orchestration:event", expect.any(Function), { target: owner });
  const handler = listen.mock.calls[0][1];
  const warning = { generation: "g", seq: "9007199254740993", eventType: "budget.warning_80" };
  handler({ payload: warning });
  handler({ payload: { generation: "g", resync: true } });
  expect(notify.mock.calls).toEqual([[warning], [{ generation: "g", resync: true }]]);
  cleanup();
  expect(release).toHaveBeenCalledTimes(1);
});

it("keeps a label-free renderer compatible with legacy decimal notices", async () => {
  label.mockReturnValue(null);
  listen.mockResolvedValue(vi.fn());
  const notify = vi.fn();
  await orchestrationListenEvents(notify);
  expect(listen.mock.calls[0][2]).toBeUndefined();
  listen.mock.calls[0][1]({ payload: "12" });
  expect(notify).toHaveBeenCalledWith({ seq: "12" });
});
