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
