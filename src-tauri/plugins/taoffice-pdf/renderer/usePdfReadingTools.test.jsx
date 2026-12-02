import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let usePdfHandTool;
let usePdfTextSelection;

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ usePdfHandTool } = await import("./usePdfHandTool.js"));
  ({ usePdfTextSelection } = await import("./usePdfTextSelection.js"));
  vi.unstubAllGlobals();
});

afterEach(() => {
  cleanup();
  document.getSelection().removeAllRanges();
});

function PointerHarness({ enabled }) {
  const handTool = usePdfHandTool(enabled);
  return <div tabIndex={0} data-testid="scroller" {...handTool}>
    <div className="taoffice-pdf-pages">Paper</div>
  </div>;
}

function sendPointer(target, name, props) {
  const event = new MouseEvent(name, { bubbles: true, cancelable: true, ...props });
  Object.defineProperties(event, { pointerId: { value: props.pointerId }, pointerType: { value: props.pointerType } });
  fireEvent(target, event);
}

it("moves the reading surface in two axes and releases the drag on a tool switch", () => {
  const { rerender } = render(<PointerHarness enabled />);
  const scroller = screen.getByTestId("scroller");
  const paper = screen.getByText("Paper");
  scroller.setPointerCapture = vi.fn();
  scroller.hasPointerCapture = () => true;
  scroller.releasePointerCapture = vi.fn();
  scroller.scrollTop = 80;
  scroller.scrollLeft = 40;

  sendPointer(paper, "pointerdown", { pointerType: "touch", pointerId: 1, clientX: 150, clientY: 150 });
  expect(scroller.setPointerCapture).not.toHaveBeenCalled();
  sendPointer(paper, "pointerdown", { pointerType: "mouse", pointerId: 2, clientX: 150, clientY: 150 });
  expect(scroller).toHaveFocus();
  expect(scroller).toHaveAttribute("data-panning", "true");
  sendPointer(scroller, "pointermove", { pointerId: 2, clientX: 100, clientY: 80 });
  expect([scroller.scrollLeft, scroller.scrollTop]).toEqual([90, 150]);

  rerender(<PointerHarness enabled={false} />);
  expect(scroller.releasePointerCapture).toHaveBeenCalledWith(2);
  expect(scroller).not.toHaveAttribute("data-panning");
  sendPointer(scroller, "pointermove", { pointerId: 2, clientX: 30, clientY: 30 });
  expect([scroller.scrollLeft, scroller.scrollTop]).toEqual([90, 150]);
});

it("retains the PDF range through WebView focus collapse and ignores it after leaving the ribbon", async () => {
  const applied = vi.fn();
  function SelectionHarness() {
    const viewport = React.useRef(null);
    const ribbon = React.useRef(null);
    const selection = usePdfTextSelection(viewport, ribbon, true);
    return <>
      <div ref={ribbon}><button disabled={!selection.selected} onClick={() => applied(selection.read()?.range.toString())}>Mark</button></div>
      <div tabIndex={0} ref={viewport}><div data-ready="true"><div className="textLayer"><span>Sample PDF</span></div></div></div>
      <button>Outside</button>
    </>;
  }
  render(<SelectionHarness />);
  const button = screen.getByRole("button", { name: "Mark" });
  const text = screen.getByText("Sample PDF").firstChild;
  const range = document.createRange();
  range.selectNodeContents(text);
  act(() => {
    document.getSelection().addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
    button.focus();
  });
  act(() => button.focus());
  await act(async () => {
    document.getSelection().removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
    await new Promise((resolve) => requestAnimationFrame(resolve));
  });
  fireEvent.click(button);
  expect(applied).toHaveBeenCalledWith("Sample PDF");

  act(() => screen.getByRole("button", { name: "Outside" }).focus());
  expect(button).toBeDisabled();
});
