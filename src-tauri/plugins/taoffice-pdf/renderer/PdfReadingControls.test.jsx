import * as React from "react";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let PdfReadingBar;
let PdfNavigationRail;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ PdfReadingBar } = await import("./PdfReadingBar.jsx"));
  ({ PdfNavigationRail } = await import("./PdfNavigationRail.jsx"));
  vi.unstubAllGlobals();
});
afterEach(cleanup);

const label = (_zh, en) => en;

function ReadingBar({ scale = 1, setZoom = vi.fn(), go = vi.fn() }) {
  const [input, setInput] = React.useState("2");
  const [error, setError] = React.useState(false);
  return <PdfReadingBar ready={scale !== null} page={2} pageCount={3} pageInput={input}
    pageError={error} onPageInput={setInput} onPageError={setError} scale={scale}
    changeZoom={vi.fn()} setZoom={setZoom} rotate={vi.fn()} go={go} label={label} />;
}

it("controls PDF zoom by a percentage, including keyboard limits and IME", () => {
  const setZoom = vi.fn();
  const { rerender } = render(<ReadingBar scale={null} setZoom={setZoom} />);
  const slider = screen.getByRole("slider", { name: "Page zoom" });
  expect(slider).toBeDisabled();

  rerender(<ReadingBar scale={1.25} setZoom={setZoom} />);
  slider.focus();
  expect(slider).toHaveAttribute("aria-valuetext", "125%");
  fireEvent.keyDown(slider, { key: "ArrowRight", isComposing: true });
  expect(setZoom).not.toHaveBeenCalled();
  fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(setZoom).toHaveBeenLastCalledWith(1.26);
  fireEvent.keyDown(slider, { key: "End" });
  expect(setZoom).toHaveBeenLastCalledWith(4);
  fireEvent.keyDown(slider, { key: "Home" });
  expect(setZoom).toHaveBeenLastCalledWith(0.2);
  fireEvent.change(slider, { target: { value: "85" } });
  expect(setZoom).toHaveBeenLastCalledWith(0.85);
  expect(slider).toHaveFocus();

  rerender(<ReadingBar scale={4} setZoom={setZoom} />);
  expect(screen.getByRole("button", { name: "Zoom in" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "Zoom out" })).toBeEnabled();
});

it("associates the page error with the field and sends only in-range pages", () => {
  const go = vi.fn();
  render(<ReadingBar go={go} />);
  const field = screen.getByRole("textbox", { name: "Page number" });
  const form = field.closest("form");
  fireEvent.change(field, { target: { value: "12" } });
  fireEvent.submit(form);
  expect(go).not.toHaveBeenCalled();
  expect(field).toHaveAccessibleDescription("Enter a page number within the document.");
  expect(field).toHaveAttribute("aria-invalid", "true");

  fireEvent.change(field, { target: { value: "3" } });
  fireEvent.submit(form);
  expect(go).toHaveBeenCalledWith(3);
  expect(field).toHaveAttribute("aria-invalid", "false");
});

it("switches PDF navigation modes with the arrow keys and keeps the active tab focused", async () => {
  const pdf = { getOutline: vi.fn().mockResolvedValue([{ title: "Appendix", dest: "second" }]) };
  const close = vi.fn();
  function Rail() {
    const [mode, setMode] = React.useState("thumbnails");
    return <PdfNavigationRail pdf={pdf} layout={[]} page={1} active mode={mode} focusPanel={false}
      onMode={setMode} onClose={close} label={label} />;
  }
  render(<Rail />);
  const thumbnails = screen.getByRole("tab", { name: "Thumbnails" });
  const outline = screen.getByRole("tab", { name: "Outline" });
  thumbnails.focus();
  fireEvent.keyDown(thumbnails, { key: "ArrowRight" });
  const panel = screen.getByRole("tabpanel");
  expect(panel).toHaveAccessibleName("Outline");
  expect(await within(panel).findByRole("button", { name: "Appendix" })).toBeVisible();
  expect(outline).toHaveFocus();
  fireEvent.keyDown(outline, { key: "Escape", isComposing: true });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(outline, { key: "Escape" });
  expect(close).toHaveBeenCalledTimes(1);
});
