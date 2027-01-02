import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { storage } from "./storage";
import { useStorageModule } from "./useStorageModule";

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); });

it("distinguishes module entry, actual use, ordinary rendering and closing", () => {
  vi.useFakeTimers();
  const wake = vi.spyOn(storage, "wake").mockResolvedValue();
  const view = renderHook((active: boolean) => useStorageModule("notes", active), { initialProps: false });
  expect(wake).not.toHaveBeenCalled();
  view.rerender(true);
  expect(wake).toHaveBeenLastCalledWith(undefined, expect.objectContaining({ reason: "module", scope: "notes" }));
  vi.advanceTimersByTime(2000);
  view.rerender(true);
  expect(wake).toHaveBeenCalledTimes(1);
  view.result.current.onClickCapture();
  expect(wake).toHaveBeenLastCalledWith(undefined, expect.objectContaining({ reason: "activity", scope: "notes" }));
  view.result.current.onInputCapture();
  expect(wake).toHaveBeenCalledTimes(2);
  view.unmount();
  expect(wake).toHaveBeenLastCalledWith(undefined, { reason: "activity", visibility: "visible" });
});

it("preserves source and window identity without passing paths or form values", () => {
  const wake = vi.spyOn(storage, "wake").mockResolvedValue();
  const view = renderHook(() => useStorageModule("files", true, "only-this-space"));
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(wake).toHaveBeenLastCalledWith(undefined, {
    reason: "window", scope: "files", sourceId: "only-this-space", visibility: "hidden",
  });
  hidden.mockRestore();
  view.unmount();
  wake.mockClear();
  document.dispatchEvent(new Event("visibilitychange"));
  expect(wake).not.toHaveBeenCalled();
});
