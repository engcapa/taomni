import { beforeEach, expect, it, vi } from "vitest";
import { useBrowserStore } from "../../stores/browserStore";
import { readyTabs, webTab } from "./closeTestSupport";
import { noteMainBrowserOpen, retireEmptyMain } from "./emptyMain";

const release = vi.hoisted(() => vi.fn());
vi.mock("../ipc/browser", async original => ({
  ...await original<typeof import("../ipc/browser")>(),
  browserRetireEmptyMain: release,
}));

const read = useBrowserStore.getState;
const refresh = vi.fn(async () => read().snapshot);
const mount = vi.fn(async () => null);
const detach = vi.fn(async () => {});
const app = { activeSideTab: "browser", setActiveSideTab: vi.fn() };
const settle = () => retireEmptyMain(read, () => app);

beforeEach(() => {
  vi.clearAllMocks();
  release.mockReset().mockResolvedValue(true);
  app.activeSideTab = "browser";
  readyTabs([], { epoch: 3, leaseId: "retiring" });
  useBrowserStore.setState({
    mountBrowser: mount, releaseBrowser: detach, refreshBrowserSnapshot: refresh,
  });
});

it("navigates away once only after Core atomically releases the empty main lease", async () => {
  await Promise.all([settle(), settle()]);
  expect(release).toHaveBeenCalledExactlyOnceWith({ leaseId: "retiring", epoch: 3, groupId: "group-main" });
  expect(detach).toHaveBeenCalledTimes(1);
  expect(app.setActiveSideTab).toHaveBeenCalledExactlyOnceWith("sessions");
  expect(mount).not.toHaveBeenCalled();
});

it.each(["returning", "lost"] as const)(
  "keeps the original receiver until the release is confirmed (%s)",
  async reason => {
    if (reason === "lost") release.mockRejectedValueOnce(new Error("reply lost"));
    else release.mockResolvedValueOnce(false);
    await settle();
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(detach).not.toHaveBeenCalled();
    expect(app.setActiveSideTab).not.toHaveBeenCalled();
    expect(mount).not.toHaveBeenCalled();
  },
);

it("processes an open that won after retirement but before the release reply", async () => {
  const result = settle();
  noteMainBrowserOpen();
  await result;
  expect(detach).toHaveBeenCalledTimes(1);
  expect(mount).toHaveBeenCalledTimes(1);
  expect(detach.mock.invocationCallOrder[0]).toBeLessThan(mount.mock.invocationCallOrder[0]);
  expect(app.setActiveSideTab).not.toHaveBeenCalled();
});

it("never releases a new mount or returns it to sessions", async () => {
  const result = settle();
  readyTabs([webTab("returned", 0)], { leaseId: "new" });
  await result;
  expect(detach).not.toHaveBeenCalled();
  expect(refresh).not.toHaveBeenCalled();
  expect(app.setActiveSideTab).not.toHaveBeenCalled();
});

it("ignores a detached surface, a populated group and a background window", async () => {
  useBrowserStore.setState({ windowLabel: "browser-other" });
  await settle();
  readyTabs([webTab("draft", 0)]);
  await settle();
  readyTabs([]);
  app.activeSideTab = "sessions";
  await settle();
  expect(release).not.toHaveBeenCalled();
});
