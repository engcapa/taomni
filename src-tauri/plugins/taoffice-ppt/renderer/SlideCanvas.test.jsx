import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let SlideCanvas;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ SlideCanvas } = await import("./SlideCanvas.jsx"));
  vi.unstubAllGlobals();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("returns focus on a native Escape release and preserves active IME composition", () => {
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback) { this.callback = callback; }
    observe() { this.callback([{ contentRect: { height: 300, width: 400 } }]); }
    disconnect() {}
  });
  const box = { id: "shape", paragraphs: [{ id: "shape:0", text: "Title" }] };
  const edit = vi.fn();
  render(<SlideCanvas width={400} height={300} active boxes={[box]} draft={{ edits: new Map(), edit }}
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
