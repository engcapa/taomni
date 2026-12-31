import { expect, it, vi } from "vitest";
import { attachViewerHost, hasViewerHost } from "./viewerHosts";

it("keeps a shared key alive until the last release and runs cleanup once", async () => {
  const release = vi.fn();
  const a = attachViewerHost("one", release);
  const b = attachViewerHost("one", release);
  const c = attachViewerHost("other", release);
  a();
  a();
  c();
  await Promise.resolve();
  expect(release).toHaveBeenCalledTimes(1);
  expect(hasViewerHost("one")).toBe(true);
  expect(hasViewerHost("other")).toBe(false);
  b();
  expect(hasViewerHost("one")).toBe(true);
  await Promise.resolve();
  expect(release).toHaveBeenCalledTimes(2);
  expect(hasViewerHost("one")).toBe(false);
});

it("does not let queued cleanup release a replacement even when both retire in one turn", async () => {
  const first = vi.fn();
  const last = vi.fn();
  attachViewerHost("copy", first)();
  attachViewerHost("copy", last)();
  await Promise.resolve();
  expect(first).not.toHaveBeenCalled();
  expect(last).toHaveBeenCalledOnce();
  expect(hasViewerHost("copy")).toBe(false);
});
