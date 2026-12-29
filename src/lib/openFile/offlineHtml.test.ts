import { afterEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "../../stores/appStore";
import type { OpenLocalHtmlRequest, PreviewOpenSuccess } from "./localHtml";
import { offlineHtml, openOfflineHtml } from "./offlineHtml";

const path = "/tmp/copy/static.htm";
const request: OpenLocalHtmlRequest = { documentKey: path, path, source: "remote-temp" };
const opened: PreviewOpenSuccess = {
  kind: "opened", source: request.source, ownerId: "report", previewRef: "preview:report", path,
};

afterEach(() => {
  vi.restoreAllMocks();
  useAppStore.setState({ activeSideTab: "home" });
});

describe("activation after a temporary document handoff", () => {
  it("preserves the receipt when selecting the preview deactivates the source", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    vi.spyOn(offlineHtml, "open").mockResolvedValueOnce(opened);
    const stillCurrent = () => useAppStore.getState().activeSideTab === "explorer";
    await expect(openOfflineHtml({ ...request, stillCurrent })).resolves.toEqual(opened);
    expect(useAppStore.getState().activeSideTab).toBe("html-preview");
    expect(stillCurrent()).toBe(false);
  });

  it.each(["aborted", "superseded"])("retains a claimed copy without taking focus if %s", async reason => {
    useAppStore.setState({ activeSideTab: "explorer" });
    const controller = new AbortController();
    let current = true;
    const receipt = { ...opened, kind: "reused" as const };
    vi.spyOn(offlineHtml, "open").mockImplementationOnce(async () => {
      if (reason === "aborted") controller.abort();
      else current = false;
      return receipt;
    });
    await expect(openOfflineHtml({
      ...request, signal: controller.signal, stillCurrent: () => current,
    })).resolves.toEqual(receipt);
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
  });

  it("propagates withdrawal before ownership and suppresses stale local activation", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    const open = vi.spyOn(offlineHtml, "open");
    open.mockResolvedValueOnce({ kind: "cancelled" });
    await expect(openOfflineHtml(request)).resolves.toEqual({ kind: "cancelled" });
    open.mockResolvedValueOnce({ ...opened, source: "local" });
    await expect(openOfflineHtml({ ...request, source: "local", stillCurrent: () => false }))
      .resolves.toEqual({ kind: "stale" });
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
  });
});
