import * as React from "react";
import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("keeps the active replacement on its paragraph when pagination rebuilds the layout", async () => {
  vi.stubGlobal("__taomniHost", { React });
  const { useWordFind } = await import("./useWordFind.js");
  vi.useFakeTimers();
  const paragraph = (id, text) => ({ kind: "paragraph", text, paragraph: { id, text } });
  const pages = () => [
    [paragraph(1, "Baseline plan & owners")],
    [paragraph(2, "Owner approval is required.")],
  ];
  const draft = { edits: new Map(), replaceEdits: vi.fn(() => true) };
  const workspace = { current: null };
  const previewFrame = { current: null };
  const label = (_zh, en) => en;
  const { result, rerender } = renderHook(
    (layout) => useWordFind({ active: true, platform: "linux", layout, draft, workspace, previewFrame, label }),
    { initialProps: { pages: pages() } },
  );
  act(() => result.current.launch(null, true));
  act(() => result.current.setSearch("owner"));
  act(() => vi.advanceTimersByTime(150));
  act(() => result.current.move(1));
  expect(result.current.index).toBe(1);

  rerender({ pages: [pages().flat()] });
  expect(result.current.index).toBe(1);
  act(() => result.current.setReplacement("Reviewer"));
  act(() => result.current.replace(false));

  expect(draft.replaceEdits).toHaveBeenCalledExactlyOnceWith(new Map([[2, "Reviewer approval is required."]]));
});

it("triggers Replace with Ctrl+H on Linux and Shift+Cmd+H on macOS while leaving Cmd+H unbound", async () => {
  vi.stubGlobal("__taomniHost", { React });
  const { useWordFind } = await import("./useWordFind.js");
  const draft = { edits: new Map(), replaceEdits: vi.fn(() => true) };
  const workspace = { current: document.createElement("div") };
  const previewFrame = { current: null };
  const label = (_zh, en) => en;
  const makeEvent = (overrides) => ({
    key: "h",
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    altKey: false,
    defaultPrevented: false,
    nativeEvent: { isComposing: false, keyCode: 72 },
    target: workspace.current,
    preventDefault: vi.fn(),
    stopPropagation: vi.fn(),
    ...overrides,
  });

  const onReplaceLinux = vi.fn();
  const linux = renderHook(
    ({ layout }) => useWordFind({
      active: true, platform: "linux", layout, draft, workspace, previewFrame,
      canReplace: true, onReplace: onReplaceLinux, label,
    }),
    { initialProps: { layout: null } },
  );
  let handled = false;
  act(() => { handled = linux.result.current.keyboard(makeEvent({ ctrlKey: true })); });
  expect(handled).toBe(true);
  expect(onReplaceLinux).toHaveBeenCalledOnce();
  expect(linux.result.current.open).toBe(true);
  expect(linux.result.current.showReplace).toBe(false);
  linux.rerender({ layout: { pages: [] } });
  expect(linux.result.current.showReplace).toBe(true);

  const onReplaceMac = vi.fn();
  const mac = renderHook(() => useWordFind({
    active: true, platform: "macos", layout: { pages: [] }, draft, workspace, previewFrame,
    canReplace: true, onReplace: onReplaceMac, label,
  }));
  act(() => { handled = mac.result.current.keyboard(makeEvent({ metaKey: true })); });
  expect(handled).toBe(false);
  expect(onReplaceMac).not.toHaveBeenCalled();
  expect(mac.result.current.open).toBe(false);

  act(() => { handled = mac.result.current.keyboard(makeEvent({ metaKey: true, shiftKey: true })); });
  expect(handled).toBe(true);
  expect(onReplaceMac).toHaveBeenCalledOnce();
  expect(mac.result.current.showReplace).toBe(true);
});
