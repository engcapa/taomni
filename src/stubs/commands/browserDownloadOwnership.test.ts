import { afterEach, expect, it } from "vitest";
import type { BrowserAction, BrowserMount } from "../../lib/ipc/browser";
import { invokeBrowser, resetBrowserStubTimersForTests } from "./browser";
import { loadState, resetBrowserStubForTests } from "./browserStubState";
import { offerDownload } from "./browserStubEngine";

const start = location.href;
afterEach(() => {
  history.replaceState(null, "", start);
  resetBrowserStubTimersForTests();
  resetBrowserStubForTests();
});
const open = (mountId: string) => invokeBrowser<BrowserMount>("browser_open", { mountId, protocol: 1 });
const action = (m: BrowserMount, id: string, value: BrowserAction) =>
  invokeBrowser<{ result?: { taskId?: string } }>("browser_apply", {
    leaseId: m.leaseId, epoch: m.epoch, requestId: id, baseRevision: loadState().revision, action: value,
  });

it("projects and mutates only the download owned by the caller, including on fresh mounts", async () => {
  resetBrowserStubForTests();
  const main = await open("main-owner");
  const state = loadState();
  offerDownload(state, "main", undefined, "https://example.test/download");
  const offerId = state.offers[0].offerId;
  history.replaceState(null, "", "#browser=isolated");
  const child = await open("second-owner");
  expect(child.snapshot.offers).toEqual([]);
  await expect(action(child, "child-choose", { type: "download.choose", offerId, path: null }))
    .rejects.toMatchObject({ code: "STALE_OWNER", detailId: "offer-owner" });
  history.replaceState(null, "", start);
  const accepted = await action(main, "main-choose", { type: "download.choose", offerId, path: "/fixture/owned.bin" });
  const taskId = accepted.result!.taskId!;
  expect(taskId).toBeTruthy();
  history.replaceState(null, "", "#browser=isolated");
  const again = await open("second-remount");
  expect(again.snapshot.downloads).toEqual([]);
  for (const type of ["download.pause", "download.resume", "download.cancel", "download.retry",
    "download.removeRecord", "download.cleanup", "download.reveal"] as const) {
    await expect(action(again, type, { type, taskId })).rejects.toMatchObject({ code: "STALE_OWNER", detailId: "task-owner" });
  }
  history.replaceState(null, "", start);
  expect((await open("main-remount")).snapshot.downloads.map((v) => v.id)).toContain(taskId);
});
