import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let SlideCanvas;
let useSlideTextCommands;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ SlideCanvas } = await import("./SlideCanvas.jsx"));
  ({ useSlideTextCommands } = await import("./SlideTextCommands.jsx"));
  vi.unstubAllGlobals();
});

it.each(["linux", "macos"])("keeps the desktop reload guard while right-aligning only active slide text on %s", (platform) => {
  const paragraph = { id: "shape:0", shapeId: "shape", text: "Title" };
  const page = { paragraphs: [paragraph] };
  const box = { id: "shape", paragraphs: page.paragraphs, paragraphStyles: new Map([[paragraph.id, { alignment: "l" }]]) };
  const draft = { edits: new Map(), edit: vi.fn() };
  const label = (_, english) => english;
  const mod = platform === "macos" ? { metaKey: true } : { ctrlKey: true };
  const guard = (event) => { if (event.key === "r" && (event.ctrlKey || event.metaKey)) event.preventDefault(); };
  window.addEventListener("keydown", guard, true);

  function Presentation({ active = true }) {
    const args = { draft, active, boxes: [box], platform, label };
    const textCommands = useSlideTextCommands({ ...args, page, available: true, busy: false });
    return <><button type="button">Outside the canvas</button>
      {textCommands.fontButtons}{textCommands.paragraphButtons}
      <SlideCanvas {...args} extent={{ width: 400, height: 300 }} textCommands={textCommands} />
    </>;
  }

  function right(target, more = {}) {
    const event = new KeyboardEvent("keydown", { key: "r", bubbles: true, cancelable: true, ...mod, ...more });
    fireEvent(target, event);
    return event;
  }

  try {
    render(<Presentation />);
    const outside = screen.getByRole("button", { name: "Outside the canvas" });
    expect(right(outside).defaultPrevented).toBe(true);
    expect(draft.edit).not.toHaveBeenCalled();

    fireEvent.keyDown(screen.getByRole("button", { name: "Slide text box · Title" }), { key: "Enter" });
    const text = screen.getByRole("textbox", { name: "Text box paragraph 1" });
    expect(right(text, { shiftKey: true }).defaultPrevented).toBe(true);
    fireEvent.compositionStart(text);
    right(text, { isComposing: true });
    fireEvent.compositionEnd(text, { data: "" });
    expect(draft.edit).not.toHaveBeenCalled();

    expect(right(text).defaultPrevented).toBe(true);
    expect(draft.edit).toHaveBeenCalledExactlyOnceWith("shape:0#paragraph-align", "r", "l");
    expect(document.activeElement).toBe(text);
    right(text, { repeat: true });
    expect(draft.edit).toHaveBeenCalledTimes(1);
  } finally {
    window.removeEventListener("keydown", guard, true);
  }
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("returns focus on a native Escape release and preserves active IME composition", () => {
  const box = { id: "shape", paragraphs: [{ id: "shape:0", text: "Title" }] };
  const edit = vi.fn();
  render(<SlideCanvas extent={{ width: 400, height: 300 }} active boxes={[box]} draft={{ edits: new Map(), edit }}
    label={(_, english) => english} />);
  const target = screen.getByRole("button", { name: "Slide text box · Title" });
  fireEvent.keyDown(target, { key: "Enter" });
  const input = screen.getByRole("textbox", { name: "Text box paragraph 1" });
  expect(document.activeElement).toBe(input);
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Escape", keyCode: 229, isComposing: true });
  fireEvent.compositionEnd(input, { data: "" });
  fireEvent.keyUp(input, { key: "Escape" });
  expect(document.activeElement).toBe(input);
  fireEvent.keyUp(input, { key: "Escape" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Slide text box · Title" }));
});
